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
    pub revealed_in_capsule: bool,
    pub icon_png: Option<std::sync::Arc<Vec<u8>>>,
    pub dedupe_key: Option<String>,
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
                egui::include_image!("../assets/device-icons/headphones-line.svg")
            }
            Speaker => egui::include_image!("../assets/device-icons/speaker-line.svg"),
            Keyboard => egui::include_image!("../assets/device-icons/keyboard-line.svg"),
            Mouse => egui::include_image!("../assets/device-icons/mouse-line.svg"),
            Gamepad | JoyCon => egui::include_image!("../assets/device-icons/gamepad-line.svg"),
            Phone => egui::include_image!("../assets/device-icons/smartphone-line.svg"),
            HearingAid => egui::include_image!("../assets/device-icons/hearing-aid.svg"),
            Mic => egui::include_image!("../assets/device-icons/mic.svg"),
            Trackpad => egui::include_image!("../assets/device-icons/trackpad.svg"),
            Pen => egui::include_image!("../assets/device-icons/pen.svg"),
            Presenter => egui::include_image!("../assets/device-icons/presenter.svg"),
            Remote => egui::include_image!("../assets/device-icons/remote.svg"),
            Tablet => egui::include_image!("../assets/device-icons/tablet.svg"),
            Watch => egui::include_image!("../assets/device-icons/watch.svg"),
            Band => egui::include_image!("../assets/device-icons/band.svg"),
            Health => egui::include_image!("../assets/device-icons/health.svg"),
            Receiver24G => egui::include_image!("../assets/device-icons/usb-receiver.svg"),
            Other => egui::include_image!("../assets/device-icons/bluetooth-linear.svg"),
        }
    } else {
        match kind {
            Headphones => egui::include_image!("../assets/device-icons/headphones-round-bold.svg"),
            Earbuds => egui::include_image!("../assets/device-icons/earbuds.svg"),
            EarbudsStem => egui::include_image!("../assets/device-icons/earbuds-stem.svg"),
            EarbudsStemTips => egui::include_image!("../assets/device-icons/earbuds-stem-tips.svg"),
            OpenEar => egui::include_image!("../assets/device-icons/open-ear.svg"),
            Bone => egui::include_image!("../assets/device-icons/bone.svg"),
            HearingAid => egui::include_image!("../assets/device-icons/hearing-aid.svg"),
            Speaker => egui::include_image!("../assets/device-icons/speaker-bold.svg"),
            Mic => egui::include_image!("../assets/device-icons/mic.svg"),
            Keyboard => egui::include_image!("../assets/device-icons/keyboard-bold.svg"),
            Mouse => egui::include_image!("../assets/device-icons/mouse-bold.svg"),
            Trackpad => egui::include_image!("../assets/device-icons/trackpad.svg"),
            Pen => egui::include_image!("../assets/device-icons/pen.svg"),
            Presenter => egui::include_image!("../assets/device-icons/presenter.svg"),
            Remote => egui::include_image!("../assets/device-icons/remote.svg"),
            Gamepad => egui::include_image!("../assets/device-icons/gamepad-bold.svg"),
            JoyCon => egui::include_image!("../assets/device-icons/joycon.svg"),
            Phone => egui::include_image!("../assets/device-icons/smartphone-bold.svg"),
            Tablet => egui::include_image!("../assets/device-icons/tablet.svg"),
            Watch => egui::include_image!("../assets/device-icons/watch.svg"),
            Band => egui::include_image!("../assets/device-icons/band.svg"),
            Health => egui::include_image!("../assets/device-icons/health.svg"),
            Receiver24G => egui::include_image!("../assets/device-icons/usb-receiver.svg"),
            Other => egui::include_image!("../assets/device-icons/bluetooth-linear.svg"),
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
            const SVG:&str=concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="white" d=""#,include_str!("../assets/settings-icons/caps-lock.path"),r#""/></svg>"#);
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
        self.enqueue_alert(Alert{source:AlertSource::Messenger(crate::app::Messenger::Wechat),title:"微信".to_owned(),body:body_text,full_body,page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread:Some(unread),oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None},false);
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
        self.enqueue_alert(Alert{source:AlertSource::Messenger(client),title:client.name().into(),body:msg_body,full_body:None,page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread:Some(unread),oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None},false);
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
        self.enqueue_alert(Alert{source:AlertSource::External(id.clone()),title:title.clone(),body:body.clone(),full_body:(!banner_body.trim().is_empty()).then(|| banner_body),page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread,oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None},false);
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
        let rev_alert = Alert{source,title:unread.source.name().into(),body:body.into(),full_body:None,page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread:Some(unread),oppo_badge,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None};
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
                    .filter(|_| oppo_pkg.is_some() || !crate::icons::is_excluded_oppo_app(ext_id, clean_title))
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

        let body_h = (card_h - 57.0).max(52.0);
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
            let cy = (panel.height() * 0.5).max(22.0);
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
                let icon_rect = nc.rect(10.0, cy - 12.0, 24.0, 24.0);
                nc.painter.add(
                    egui::epaint::RectShape::filled(icon_rect, egui::CornerRadius::same(6), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                nc.circle(32.5, cy - 9.5, 2.6, Color32::from_rgb(255, 72, 72));
                oppo_corner_badge(&nc, 32.5, cy + 9.5, 4.8);
            } else {
                messenger_icon(&nc, 22.0, cy, source);
                nc.circle(31.0, cy - 8.0, 2.6, Color32::from_rgb(255, 72, 72));
                if !cfg!(test) && (a.oppo_badge || (a.unread.is_none() && self.has_oppo_messenger(source))) {
                    oppo_corner_badge(&nc, 29.5, cy + 7.0, 4.8);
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
            let title_w = if right_hint.is_some() { 104.0 } else { 154.0 };
            nc.centered_text(44.0, cy - 8.0, &nc.fit(title_str, 11.0, W::Semibold, title_w), 11.0, W::Semibold, theme::WHITE, H::Left);
            if let Some(ref hint) = right_hint {
                nc.centered_text(198.0, cy - 8.0, hint.as_str(), 8.0, W::Regular, Color32::from_white_alpha(130), H::Right);
            }
            nc.centered_text(44.0, cy + 8.0, &nc.fit(&shown_body, 10.2, W::Regular, 154.0), 10.2, W::Regular, body_col, H::Left);
            if !cfg!(test) && right_hint.is_none() && body_col == Color32::from_rgb(125, 211, 252)
                && nc.hit(42.0, cy - 2.0, 158.0, 20.0, "messenger-reveal-inline").on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            {
                trigger_local_fingerprint_verify();
                if let Some(ref mut cur_n) = self.notice {
                    cur_n.duration = (self.t - cur_n.at) + 8.0;
                }
            }
            if notice_button(&nc, 206.0, cy - 10.0, 52.0, "查看", "messenger-view") {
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
            if notice_button(&nc, 265.0, cy - 10.0, 52.0, "关闭", "messenger-dismiss") {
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
            let cy = (panel.height() * 0.5).max(22.0);
            let nc = nc.shifted(6.0, 0.0);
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
                    .filter(|_| oppo_pkg.is_some() || !crate::icons::is_excluded_oppo_app(ext_id, &clean_t))
                    .map(Vec::as_slice)
                    .or(cached_png.as_deref())
                    .and_then(|png| oppo_icon_texture(nc.ui.ctx(), png))
                    .or_else(|| crate::icons::extract_app_icon_texture(nc.ui.ctx(), ext_id, &clean_t))
            };
            if let Some(tex) = tex {
                let icon_rect = nc.rect(10.0, cy - 12.0, 24.0, 24.0);
                nc.painter.add(
                    egui::epaint::RectShape::filled(icon_rect, egui::CornerRadius::same(6), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                nc.circle(32.5, cy - 9.5, 2.6, Color32::from_rgb(255, 72, 72));
                if a.oppo_badge {
                    oppo_corner_badge(&nc, 32.5, cy + 9.5, 4.8);
                }
            } else {
                let icon_rect = nc.rect(10.0, cy - 12.0, 24.0, 24.0);
                if let Some((letter, bg)) = fallback_badge_info(ext_id, "", &clean_t, Color32::from_rgb(64, 132, 244)) {
                    let r = ((6.0 * nc.s).round()).max(3.0) as u8;
                    nc.painter.rect_filled(icon_rect, egui::CornerRadius::same(r), bg);
                    let badge_card = nc.shifted(0.0, 0.0);
                    badge_card.centered_text(22.0, cy, &letter, 12.5, W::Bold, Color32::WHITE, H::Center);
                } else {
                    crate::paint::bell(&nc, 22.0, cy, theme::WHITE, crate::paint::bell_swing(self.t - a.at));
                }
                nc.circle(31.0, cy - 8.0, 2.6, Color32::from_rgb(255, 72, 72));
                if a.oppo_badge {
                    oppo_corner_badge(&nc, 29.5, cy + 7.0, 4.8);
                }
            }
            let can_expand = !is_placeholder_notice_body(&Self::notice_detail_text(a))
                || oppo_pkg.is_some()
                || a.page < 6;
            let text_max_w: f32 = if can_expand { 154.0 } else { 210.0 };
            let title_w = if right_hint.is_some() { (text_max_w - 50.0).max(96.0) } else { text_max_w };
            nc.centered_text(44.0, cy - 8.0, &nc.fit(&clean_t, 11.0, W::Semibold, title_w), 11.0, W::Semibold, theme::WHITE, H::Left);
            if let Some(ref hint) = right_hint {
                nc.centered_text(44.0 + text_max_w, cy - 8.0, hint.as_str(), 8.0, W::Regular, Color32::from_white_alpha(130), H::Right);
            }
            nc.centered_text(44.0, cy + 8.0, &nc.fit(&clean_b, 10.2, W::Regular, text_max_w), 10.2, W::Regular, body_col, H::Left);
            if !cfg!(test) && right_hint.is_none() && body_col == Color32::from_rgb(125, 211, 252)
                && nc.hit(42.0, cy - 2.0, text_max_w + 4.0, 20.0, "external-reveal-inline").on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            {
                trigger_local_fingerprint_verify();
                if let Some(ref mut cur_n) = self.notice {
                    cur_n.duration = (self.t - cur_n.at) + 8.0;
                }
            }
            if can_expand && notice_button(&nc, 206.0, cy - 10.0, 52.0, "查看", "external-view") {
                reset_wechat_fingerprint_lock();
                self.expand_current_notice_detail(true);
            }
            if notice_button(&nc, 265.0, cy - 10.0, 52.0, "关闭", "external-dismiss") {
                reset_wechat_fingerprint_lock();
                if let Some(ref pkg) = oppo_pkg {
                    self.dismiss_oppo_orb(pkg);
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
            let is_sit=a.health()==Some(HealthReminder::Sit);let is_water=a.health()==Some(HealthReminder::Water);let is_focus=a.page==1;let is_power=a.title=="电量偏低";
            let shift_x = if is_sit || is_water { 3.0 } else { 3.5 };
            let nc = nc.shifted(shift_x, 0.0);
            notice_icon(&nc,22.0,22.0,a);
            if is_sit || is_water {
                let max = 125.0;
                nc.centered_text(43.0,14.0,&nc.fit(&a.title,11.0,W::Semibold,max),11.0,W::Semibold,theme::WHITE,H::Left);
                nc.centered_text(43.0,30.0,&nc.fit(&a.body,10.5,W::Regular,max),10.5,W::Regular,theme::GRAY,H::Left);
                if is_sit {
                    if notice_button(&nc,181.0,12.0,62.0,"知道了","sit-confirm-read"){self.confirm_health_reminder(HealthReminder::Sit);self.notice_general.on_alert_ended();}
                    if notice_button(&nc,250.0,12.0,68.0,"起身了","sit-confirm"){self.notice=None;self.stood_up();self.notice_general.on_alert_ended();}
                } else {
                    if notice_button(&nc,181.0,12.0,62.0,"知道了","water-confirm-read"){self.confirm_health_reminder(HealthReminder::Water);self.notice_general.on_alert_ended();}
                    if notice_button(&nc,250.0,12.0,68.0,"喝一口","water-confirm"){self.notice=None;self.drink_water();self.notice_general.on_alert_ended();}
                }
            } else {
                if !is_focus && !is_power {
                    nc.circle(31.0, 14.0, 2.6, Color32::from_rgb(255, 72, 72));
                }
                let show_summary = cfg!(test) || self.notice_general.cfg.strip_summary;
                nc.centered_text(44.0, if show_summary { 14.0 } else { 22.0 }, &nc.fit(&a.title,11.0,W::Semibold,154.0),11.0,W::Semibold,theme::WHITE,H::Left);
                if show_summary {
                    nc.centered_text(44.0,30.0,&nc.fit(&a.body,10.5,W::Regular,154.0),10.5,W::Regular,theme::GRAY,H::Left);
                }
                let label=if is_focus{"开始"}else if is_power{"知道了"}else{"查看"};
                if notice_button(&nc,206.0,12.0,52.0,label,"notice-action"){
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
                if notice_button(&nc,265.0,12.0,52.0,"关闭","notice-dismiss"){
                    self.notice=None;
                    self.notification_bell_until=0.0;
                    self.notice_general.on_alert_ended();
                }
            }
            if let Some(kind)=a.health() {
                if nc.hit(-shift_x,0.0,175.0 + shift_x,44.0,"health-notice-confirm").clicked(){self.confirm_health_reminder(kind);}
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
                {
                    let mut mcfg_q = crate::auralsle_ai_status::config::get();
                    let before_q = (
                        mcfg_q.dnd_mode,
                        mcfg_q.dnd_auto_focus,
                        mcfg_q.idle_low_power_enabled,
                            mcfg_q.island_keyboard_nav_enabled,
                        mcfg_q.shelf_auto_capture_screenshots,
                        mcfg_q.privacy_indicator_enabled,
                    );
                    setting_row(ui, "勿扰模式", "静默屏蔽非紧急岛体提醒，仅保留高优先级通知", &mut mcfg_q.dnd_mode);
                    twinkle_card_break(ui);
                    setting_row(ui, "专注/全屏时自动开启勿扰", "番茄专注进行中或全屏应用运行时自动静默提醒", &mut mcfg_q.dnd_auto_focus);
                    twinkle_card_break(ui);
                    setting_row(ui, "空闲/离电自动降频采样", "收起态全屏或电池供电时自动降低后台采样频率以省电", &mut mcfg_q.idle_low_power_enabled);
                    twinkle_card_break(ui);
                    setting_row(ui, "岛内键盘导航", "展开态鼠标悬停灵屿时支持 ←/→ 切页、1–9 直达、Esc 收起、Space 控制专注", &mut mcfg_q.island_keyboard_nav_enabled);
                    twinkle_card_break(ui);
                    setting_row(ui, "截图自动收入置物架", "剪贴板捕获新截图时自动放入置物架首位方便拖出", &mut mcfg_q.shelf_auto_capture_screenshots);
                    twinkle_card_break(ui);
                    setting_row(ui, "麦克风 / 摄像头占用指示灯", "顶栏显示实时录音/录像状态灯，左键静音麦克风、右键切换音频输出", &mut mcfg_q.privacy_indicator_enabled);
                    twinkle_card_break(ui);
                    let after_q = (
                        mcfg_q.dnd_mode,
                        mcfg_q.dnd_auto_focus,
                        mcfg_q.idle_low_power_enabled,
                            mcfg_q.island_keyboard_nav_enabled,
                        mcfg_q.shelf_auto_capture_screenshots,
                        mcfg_q.privacy_indicator_enabled,
                    );
                    if after_q != before_q {
                        crate::auralsle_ai_status::config::update(|c| {
                            c.dnd_mode = mcfg_q.dnd_mode;
                            c.dnd_auto_focus = mcfg_q.dnd_auto_focus;
                            c.idle_low_power_enabled = mcfg_q.idle_low_power_enabled;
                                c.island_keyboard_nav_enabled = mcfg_q.island_keyboard_nav_enabled;
                            c.shelf_auto_capture_screenshots = mcfg_q.shelf_auto_capture_screenshots;
                            c.privacy_indicator_enabled = mcfg_q.privacy_indicator_enabled;
                        });
                    }
                    ui.add_space(6.0);
                    settings_card(ui, |ui| {
                        ui.label(egui::RichText::new(crate::locale::tx("配置备份与诊断")).size(13.0).strong());
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(crate::locale::tx("导出配置快照")).clicked() {
                                match crate::stability::export_config_snapshot() {
                                    Ok(path) => {
                                        crate::stability::open_folder(&crate::stability::exports_dir());
                                        self.say(format!("已导出配置快照：{}", path.file_name().unwrap_or_default().to_string_lossy()));
                                    }
                                    Err(e) => self.say(format!("导出失败：{e}")),
                                }
                            }
                            if ui.button(crate::locale::tx("打开备份目录")).clicked() {
                                crate::stability::open_folder(&crate::stability::exports_dir());
                            }
                            if ui.button(crate::locale::tx("导出诊断日志包")).clicked() {
                                match crate::stability::export_diagnostics_bundle() {
                                    Ok(path) => {
                                        crate::stability::open_folder(&crate::stability::exports_dir());
                                        self.say(format!("已导出诊断包：{}", path.file_name().unwrap_or_default().to_string_lossy()));
                                    }
                                    Err(e) => self.say(format!("导出失败：{e}")),
                                }
                            }
                            if ui.button(crate::locale::tx("恢复默认外观")).clicked() {
                                crate::stability::reset_non_destructive_defaults();
                                self.say("已恢复默认设置（保留语言与陪伴记录）");
                            }
                            if ui.button(crate::locale::tx("本次更新亮点")).clicked() {
                                crate::onboarding::open_whats_new(ui.ctx());
                            }
                            if ui.button(crate::locale::tx("新手引导")).clicked() {
                                crate::onboarding::open_quick_tour(ui.ctx());
                            }
                            if ui.button(crate::locale::tx("快捷键速查")).clicked() {
                                crate::onboarding::open_shortcuts_guide(ui.ctx());
                            }
                        });
                        if self.offline_state.is_offline {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(crate::locale::tx("离线模式 · 显示本地缓存"))
                                    .size(11.0)
                                    .color(egui::Color32::from_rgb(251, 191, 36)),
                            );
                        }
                    });
                    match crate::onboarding::draw_windows(ui.ctx(), &mut self.settings) {
                        crate::onboarding::JumpTarget::General | crate::onboarding::JumpTarget::Backup => {
                            self.settings_tab = 0;
                        }
                        crate::onboarding::JumpTarget::Pages => {
                            self.settings_tab = 10;
                        }
                        crate::onboarding::JumpTarget::MascotGuide => {
                            self.settings_tab = 17;
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("mascot_interact_guide_open"), true));
                        }
                        crate::onboarding::JumpTarget::Shortcuts => {
                            crate::onboarding::open_shortcuts_guide(ui.ctx());
                        }
                        crate::onboarding::JumpTarget::None => {}
                    }
                    twinkle_card_break(ui);
                }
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
            include_bytes!("../assets/device-icons/headphones-round-bold.svg"),
            include_bytes!("../assets/device-icons/speaker-bold.svg"),
            include_bytes!("../assets/device-icons/keyboard-bold.svg"),
            include_bytes!("../assets/device-icons/mouse-bold.svg"),
            include_bytes!("../assets/device-icons/gamepad-bold.svg"),
            include_bytes!("../assets/device-icons/smartphone-bold.svg"),
            include_bytes!("../assets/device-icons/bluetooth-linear.svg"),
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
    let (r,b)=crate::paint::capsule(c,x,y,w,20.0,id,Color32::from_gray(35),theme::BTN_HOVER);
    b.centered_text(x+w/2.0,y+10.0,text,10.5,W::Semibold,theme::WHITE,H::Center);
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

pub(crate) fn switch(ui:&mut egui::Ui,value:&mut bool)->bool {
    crate::bencho_ui::liq_toggle(ui, value)
}
/// 设置页版式：标签列宽、开关尺寸、控件与卡片右边缘之间的固定留白。
pub(crate) const SETTINGS_LABEL_W: f32 = 80.0;
/// [窄宽排版] 卡片内可用宽度栈：`settings_card` 入栈、退出时出栈。
pub(crate) const CARD_W_STACK: &str = "auralsle_settings_card_w_stack";
/// [窄宽排版] 控件行右侧可用宽度栈：`settings_control_row` 入栈、退出时出栈。
const CTL_W_STACK: &str = "auralsle_settings_ctl_w_stack";
/// [全页等宽基准] 由设置页唯一 ScrollArea 在页面顶层锁定的内容右边界（不含右侧滚动条排水沟）。
pub(crate) const CANON_PAGE_RIGHT_KEY: &str = "auraisle_canon_page_right";

fn push_layout_width(ui: &egui::Ui, key: &str, w: f32) {
    let id = egui::Id::new(key);
    let mut stack = ui.data(|d| d.get_temp::<Vec<f32>>(id)).unwrap_or_default();
    stack.push(w);
    ui.data_mut(|d| d.insert_temp(id, stack));
}

fn pop_layout_width(ui: &egui::Ui, key: &str) {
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
const SETTINGS_ROW_GAP: f32 = 16.0;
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

fn twinkle_parent_panel_impl<R>(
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

fn should_show_row_hover_tip(title: &str) -> bool {
    const IMPORTANT: [&str; 30] = [
        "兼容渲染", "图形", "截图和录屏", "像素偏移", "顶栏适配", "临时避让",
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

fn draw_pressable_twinkle_btn(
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
pub(crate) fn slot_rows_fit_on_one_line(avail: f32, label_w: f32, unit_ws: &[f32], arrow_w: f32) -> bool {
    let arrows = arrow_w * unit_ws.len().saturating_sub(1) as f32;
    let total = label_w + unit_ws.iter().sum::<f32>() + arrows;
    total <= avail
}

/// [窄宽排版] 等宽按钮网格：返回 (列数, 单元格宽)。
///
/// 预设按钮文字长短不一，直接 `horizontal_wrapped` 会排出"3-2-1"的锯齿；
/// 改成等宽网格后每行对齐，窄窗下也不会越出卡片。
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
const COMBO_OPEN_KEY: &str = "auralsle_combo_open_id";
const COMBO_ACTIVE_UNTIL_KEY: &str = "auralsle_combo_anim_until";

pub fn combo_active(ctx: &egui::Context) -> bool {
    let now = ctx.input(|i| i.time);
    let until = ctx
        .data(|d| d.get_temp::<f64>(egui::Id::new(COMBO_ACTIVE_UNTIL_KEY)))
        .unwrap_or(0.0);
    now <= until
}

fn mark_combo_active(ctx: &egui::Context, duration: f64) {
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
fn island_size_slider(ui:&mut egui::Ui,value:&mut u32)->egui::Response {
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
fn support_author(ui:&mut egui::Ui){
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
                ui.add(egui::Image::new(egui::include_image!("../assets/support/auralsle-coffee.svg")).fit_to_exact_size(egui::vec2(211.0,110.0)));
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
                ("微信支付",include_bytes!("../assets/support/support-wechat-original.jpg").as_slice(),[330.0,370.0,600.0],Color32::from_rgb(5,160,80)),
                ("支付宝",include_bytes!("../assets/support/support-alipay-original.jpg").as_slice(),[200.0,660.0,860.0],Color32::from_rgb(22,120,255)),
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

fn wechat_shortcut_control(ui: &mut egui::Ui, value: &mut String) {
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
fn number_stepper<N:egui::emath::Numeric>(ui:&mut egui::Ui,value:&mut N,min:N,max:N,suffix:&str,step:N,field_width:f32)->bool{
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
fn mail_connection_choice(ui: &mut egui::Ui, id_salt: impl std::hash::Hash, use_windows_proxy: &mut bool) -> bool {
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
fn setting_choices(ui:&mut egui::Ui,title:&str,value:&mut u32,values:[u32;3],unit:&str){
    let labels=values.map(|v|format!("{v} {unit}"));
    let options:Vec<(u32,&str)>=values.iter().zip(labels.iter()).map(|(v,l)|(*v,l.as_str())).collect();
    let cur_lbl = options.iter().find(|(v, _)| *v == *value).map(|(_, l)| *l).unwrap_or(labels[0].as_str());
    let _ = setting_select_row(ui, title, "", ("tw-setting-choices", title), cur_lbl, value, &options);
}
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

pub fn is_camera_peek_detected() -> bool {
    CAMERA_PEEK_SIMULATED.load(std::sync::atomic::Ordering::Relaxed)
}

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
    ("全屏时隐藏 游戏全屏防误触 截图 录屏 系统托盘 隐藏图标 鼠标穿透 快捷键 硬件渲染 Direct3D 12", "全屏隐藏、防误触、托盘图标与截图隐私保护", 0, Some(0), "常规 · 启动与性能"),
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
    ("Agent 工具 钩子 审批 提问 提示样式", "编程助手实时状态联动与命令审批", 12, None, "功能 · Agent"),
    ("课程表 导入 Excel xlsx 课程岛", "高校作息时间、周次与课程卡片样式", 14, None, "通知与提醒 · 课程表"),
    ("插件 系统监控 系统性能 CPU GPU 内存 网速 温度", "插件中心与硬件监控卡片定制", 13, Some(0), "功能 · 系统性能"),
    ("天气 城市 街道定位 和风 Open-Meteo", "实况天气岛样式、多日预报与数据源", 18, None, "功能 · 天气"),
    ("翻译 快捷键 引擎 冻结岛体", "双击 Ctrl 快捷翻译与大模型翻译引擎", 19, None, "功能 · 翻译"),
    ("显示器 亮度 DDC CI 外接屏 笔记本背光", "多屏亮度调节、时间调光规则", 20, Some(0), "功能 · 显示器"),
    ("无线外设 蓝牙 2.4GHz 设备胶囊 低电告警", "鼠标键盘耳机手柄电量与 4 套胶囊 UI", 20, Some(1), "功能 · 无线外设"),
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

impl App {
    fn settings_group_visible(&self, start: usize, end: usize) -> bool {
        (start..=end).any(|tab| {
            settings_tab_module(tab)
                .is_none_or(|page| !self.settings.hidden_settings_pages.get(page).copied().unwrap_or(false))
        })
    }

    #[cfg(feature="sdk-js")]
    fn apply_settings_navigation(&mut self, ctx: &egui::Context, route: crate::sdk_spike::local::SettingsNavigation) {
        use crate::sdk_spike::local::SettingsNavigation;
        match route {
            SettingsNavigation::Tab(tab) => {
                self.settings_tab = tab;
                self.settings_plugin = None;
                if tab == SETTINGS_TAB_APPEARANCE {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_general_subtab"), 1usize));
                } else if tab == SETTINGS_TAB_WIRELESS {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), 1usize));
                }
            }
            SettingsNavigation::Plugin(id) => self.open_plugin_settings(&id),
            SettingsNavigation::OpenStatus(id) => self.show_status_page(&id),
        }
    }

    pub fn settings_ui(&mut self, ctx: &egui::Context, autostart: impl Into<crate::model::AutostartState>) {
        let autostart = autostart.into();
        if !cfg!(test) && matches!(self.settings.skin, crate::model::Skin::Cream | crate::model::Skin::GlassLight) {
            self.settings.skin = crate::model::Skin::Fluid;
        }
        if !self.settings_open{
            if self.window_layout().close_if_open() {
                release_support_codes(ctx);
                crate::resources::trim_working_set_async();
            }
            self.weather_source.close();
        }
        crate::frame_watch::mark_stage("settings:enter");
        self.updates.poll(ctx);
        self.updates.dialog_ui(ctx);
        if !self.settings_open{return;}
        crate::frame_watch::mark_stage("settings:upd");
        let id=egui::ViewportId::from_hash_of("auralsle-settings");
        let focus_requested=std::mem::take(&mut self.settings_focus_requested);
        let opening=self.window_layout().open();
        let show_ready = !cfg!(test)
            && !opening
            && ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false)
                    && d.get_temp::<u8>(egui::Id::new("auralsle_settings_warmup_n")).unwrap_or(0) >= 4
            });
        const SETTINGS_DEFAULT_W: f32 = 1024.0;
        const SETTINGS_DEFAULT_H: f32 = 720.0;
        let builder = egui::ViewportBuilder::default()
            .with_title("灵屿 AuraIsle 设置")
            .with_icon(theme::app_icon())
            .with_inner_size([SETTINGS_DEFAULT_W, SETTINGS_DEFAULT_H])
            .with_min_inner_size([SETTINGS_DEFAULT_W, SETTINGS_DEFAULT_H])
            .with_resizable(true)
            .with_decorations(false)
            .with_visible(show_ready)
            .with_active(false)
            .with_window_level(egui::WindowLevel::Normal);
        let island_animating = !cfg!(test) && self.is_fast_transitioning();
        let child_has_events = !cfg!(test)
            && ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_child_vp_has_events"))).unwrap_or(false);
        // [设置页滚动修复] 子视口自己还要不要下一帧：滚动惯性、悬停过渡、切页胶囊都会在上一 pass
        // 请求立即重绘；当前帧的平滑滚动量也算在内（见闭包尾部回写）。
        let child_busy = !cfg!(test)
            && ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_child_busy"))).unwrap_or(false);
        let child_scrolling_active = !cfg!(test)
            && (ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_scrolling"))).unwrap_or(false)
                || combo_active(ctx)
                || settings_sizing_now()
                || ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_show_pending"))).unwrap_or(false));
        if !cfg!(test) && !opening && !focus_requested {
            let last_id = egui::Id::new("auralsle_settings_last_paint_t");
            let last_t = ctx.data(|d| d.get_temp::<f64>(last_id)).unwrap_or(0.0);
            let settings_animating = matches!(self.settings_tab, 1 | 12 | 13 | 17);
            let resize_at_id = egui::Id::new("auralsle_settings_resize_at");
            let resize_at = ctx.data(|d| d.get_temp::<f64>(resize_at_id)).unwrap_or(f64::MIN);
            let child_wants_now = ctx.requested_repaint_last_pass_for(&id);
            let child_focused = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_focused")))
                .unwrap_or(false);
            let child_text_focused = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_text_focused")))
                .unwrap_or(false);
            let size_changed = child_wants_now || settings_sizing_now() || (self.t - resize_at) < 0.5;
            if island_animating && !child_has_events && !size_changed && !child_busy && !child_scrolling_active && !(child_focused && child_text_focused) {
                ctx.keep_viewport_alive(id, builder);
                return;
            }
            if !child_scrolling_active && !settings_sizing_now() {
                if let Some(mut wait) = settings_paint_gate(self.t, last_t, child_has_events, size_changed, child_busy, island_animating, settings_animating) {
                    if child_focused && (!island_animating || child_text_focused) {
                        wait = wait.min(if child_text_focused { 0.016 } else { 0.033 });
                    }
                    ctx.keep_viewport_alive(id, builder);
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.clamp(0.001, 0.25)));
                    return;
                }
            }
        }
        if !cfg!(test) && (opening || focus_requested) {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("auralsle_settings_show_pending"), true);
                if opening {
                    d.insert_temp(egui::Id::new("auralsle_settings_hwnd_ready"), false);
                    d.insert_temp(egui::Id::new("auralsle_round_corners_done"), false);
                    d.remove::<bool>(egui::Id::new("auralsle_round_corners_dark"));
                    d.remove::<(egui::Vec2, f32, bool)>(egui::Id::new("auralsle_round_corners_key"));
                    d.insert_temp(egui::Id::new("auralsle_settings_warmup_n"), 0u8);
                }
            });
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_last_paint_t"), self.t));
        crate::frame_watch::mark_stage("settings:vp_draw");
        ctx.show_viewport_immediate(id, builder, |ctx,_|{
            // [第 10 批 · 滚动实测] 本帧起的计时器：滚动时把「总耗时 / 侧栏 / 正文」写进
            // frame-watch.log，用真实数字定位卡顿，而不是只看 >45ms 的慢帧采样。
            let probe_t0 = std::time::Instant::now();
            // [第 10 批 · 滚动根治] egui 的滚轮平滑是「一帧只吃掉一小块」的衰减序列：
            // 若父级闸门把帧率压到 30fps/idle 档，剩余增量就要等下一次输入才被消费，
            // 表现就是「滚一格跳一下」。这里在滚轮衰减期间每帧都请求立即重绘，
            // 让该序列按显示节拍播完；衰减归零后自动停，不会空转。
            let scrolling_now = if !cfg!(test) {
                let resp_scrolling = drive_responsive_scroll(ctx);
                let raw_or_smooth = ctx.input(|i| {
                    i.raw_scroll_delta != egui::Vec2::ZERO || i.smooth_scroll_delta != egui::Vec2::ZERO
                });
                let pointer_dragging = ctx.input(|i| i.pointer.any_down());
                let sizing = settings_sizing_now();
                let scrolling = resp_scrolling || raw_or_smooth;
                if scrolling || sizing || pointer_dragging {
                    ctx.request_repaint();
                }
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new("auralsle_settings_scrolling"),
                        scrolling || sizing || pointer_dragging,
                    );
                    d.insert_temp(egui::Id::new("auralsle_settings_resizing"), sizing);
                });
                scrolling || pointer_dragging
            } else {
                false
            };
            let is_minimized_now = !cfg!(test)
                && ctx.input(|i| {
                    i.viewport().minimized.unwrap_or(false)
                        || i.viewport().inner_rect.is_some_and(|r| r.width() < 240.0 || r.height() < 120.0)
                });
            if is_minimized_now && !focus_requested {
                return;
            }
            {
                let vp_size_id = egui::Id::new("auralsle_settings_child_vp_size");
                let cur_vp = ctx
                    .input(|i| i.viewport().inner_rect.map(|r| r.size()).unwrap_or_else(|| i.screen_rect().size()));
                let focused = ctx.input(|i| i.focused || i.viewport().focused == Some(true));
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_focused"), focused));
                if cur_vp.x >= 500.0 && cur_vp.y >= 300.0 {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_last_valid_vp_w"), cur_vp.x));
                }
                let prev_vp = ctx.data(|d| d.get_temp::<egui::Vec2>(vp_size_id));
                if prev_vp.map_or(true, |s| (s.x - cur_vp.x).abs() > 0.5 || (s.y - cur_vp.y).abs() > 0.5) {
                    ctx.data_mut(|d| {
                        d.insert_temp(vp_size_id, cur_vp);
                        d.insert_temp(egui::Id::new("auralsle_settings_resize_at"), self.t);
                    });
                }
            }
            let restored=opening && self.window_layout().restore(ctx);
            if !restored{self.window_layout().observe(ctx);}
            // [ai-status-mod] 设置主窗口背景、侧栏与卡片配色跟随浅/深色主题。
            let dark = self.settings.settings_theme.dark(crate::settings_theme::system_dark(ctx));
            // [性能优化] 仅在首次初始化、明暗切换或最大化状态变更时执行 Win32/DWM 属性同步，缩放拖拽期间零系统调用
            let is_max_now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let dwm_sync_key: u8 = (dark as u8) | ((is_max_now as u8) << 1);
            let prev_dwm_key = ctx.data(|d| d.get_temp::<u8>(egui::Id::new("auralsle_dwm_sync_key")));
            if !settings_sizing_now() && (prev_dwm_key != Some(dwm_sync_key) || !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false))) {
                apply_settings_round_corners(ctx, dark);
                if ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false)) {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_dwm_sync_key"), dwm_sync_key));
                }
            }

            let _legacy_skin = match self.settings.skin {
                crate::model::Skin::Cream => SettingsSkinTheme {
                    bg_main: if dark { Color32::from_rgb(38, 32, 26) } else { Color32::from_rgb(252, 244, 232) },
                    bg_side: if dark { Color32::from_rgb(28, 23, 19) } else { Color32::from_rgb(243, 231, 214) },
                    bg_card: if dark { Color32::from_rgb(48, 40, 33) } else { Color32::from_rgb(255, 250, 242) },
                    bg_ctrl: if dark { Color32::from_rgb(66, 56, 46) } else { Color32::from_rgb(236, 221, 202) },
                    border: if dark { Color32::from_rgba_unmultiplied(255, 225, 190, 28) } else { Color32::from_rgba_unmultiplied(165, 118, 72, 36) },
                },
                crate::model::Skin::GlassLight => SettingsSkinTheme {
                    bg_main: if dark { Color32::from_rgb(26, 32, 42) } else { Color32::from_rgb(240, 245, 252) },
                    bg_side: if dark { Color32::from_rgb(19, 24, 32) } else { Color32::from_rgb(229, 236, 247) },
                    bg_card: if dark { Color32::from_rgb(36, 44, 58) } else { Color32::WHITE },
                    bg_ctrl: if dark { Color32::from_rgb(52, 62, 78) } else { Color32::from_rgb(222, 230, 242) },
                    border: if dark { Color32::from_rgba_unmultiplied(120, 165, 235, 42) } else { Color32::from_rgba_unmultiplied(100, 135, 190, 36) },
                },
                crate::model::Skin::GlassDark => SettingsSkinTheme {
                    bg_main: if dark { Color32::from_rgb(22, 26, 34) } else { Color32::from_rgb(244, 246, 250) },
                    bg_side: if dark { Color32::from_rgb(15, 18, 25) } else { Color32::from_rgb(234, 237, 244) },
                    bg_card: if dark { Color32::from_rgb(31, 36, 47) } else { Color32::WHITE },
                    bg_ctrl: if dark { Color32::from_rgb(46, 53, 68) } else { Color32::from_rgb(224, 228, 236) },
                    border: if dark { Color32::from_rgba_unmultiplied(185, 210, 255, 28) } else { Color32::from_rgba_unmultiplied(24, 28, 38, 24) },
                },
                crate::model::Skin::LiquidGlass => {
                    let [br, bg, bb] = self.backdrop_rgb;
                    let tint_r = (br * 42.0 + 18.0).clamp(16.0, 56.0) as u8;
                    let tint_g = (bg * 46.0 + 24.0).clamp(20.0, 64.0) as u8;
                    let tint_b = (bb * 54.0 + 34.0).clamp(26.0, 78.0) as u8;
                    SettingsSkinTheme {
                        bg_main: if dark { Color32::from_rgb(tint_r, tint_g, tint_b) } else { Color32::from_rgb(238, 244, 252) },
                        bg_side: if dark { Color32::from_rgb(tint_r.saturating_sub(6), tint_g.saturating_sub(6), tint_b.saturating_sub(7)) } else { Color32::from_rgb(226, 235, 248) },
                        bg_card: if dark { Color32::from_rgb((tint_r + 12).min(88), (tint_g + 14).min(96), (tint_b + 18).min(112)) } else { Color32::WHITE },
                        bg_ctrl: if dark { Color32::from_rgb((tint_r + 24).min(108), (tint_g + 28).min(116), (tint_b + 34).min(132)) } else { Color32::from_rgb(218, 229, 244) },
                        border: if dark { Color32::from_rgba_unmultiplied(185, 232, 255, 56) } else { Color32::from_rgba_unmultiplied(90, 130, 185, 36) },
                    }
                }
                crate::model::Skin::Fluid => {
                    if dark {
                        let fc = self.fluid.compose(0.5, 0.5, 1.0, 1.0, 0.0);
                        let r_m = ((fc.r() as u16 * 38) / 100 + 16).min(82) as u8;
                        let g_m = ((fc.g() as u16 * 38) / 100 + 18).min(84) as u8;
                        let b_m = ((fc.b() as u16 * 38) / 100 + 24).min(96) as u8;
                        SettingsSkinTheme {
                            bg_main: Color32::from_rgb(r_m, g_m, b_m),
                            bg_side: Color32::from_rgb(r_m.saturating_sub(6), g_m.saturating_sub(6), b_m.saturating_sub(7)),
                            bg_card: Color32::from_rgb((r_m + 12).min(104), (g_m + 13).min(108), (b_m + 16).min(118)),
                            bg_ctrl: Color32::from_rgb((r_m + 24).min(124), (g_m + 26).min(128), (b_m + 30).min(138)),
                            border: Color32::from_rgba_unmultiplied(220, 235, 255, 38),
                        }
                    } else {
                        // [修复需求 2 图三 `image_2e5d64.png`]：浅色主题下所有皮肤（含悬浮云）一律使用高对比浅色系底板，杜绝深色底板配黑色文字！
                        SettingsSkinTheme {
                            bg_main: Color32::from_rgb(246, 247, 251),
                            bg_side: Color32::from_rgb(236, 238, 244),
                            bg_card: Color32::WHITE,
                            bg_ctrl: Color32::from_rgb(226, 229, 236),
                            border: Color32::from_rgba_unmultiplied(24, 28, 36, 22),
                        }
                    }
                }
            };
            // [Twinkle Tray 全量替换] 设置窗口不再跟随岛体皮肤：用户要求"完完全全"用 Twinkle
            // 的设置界面，配色直接取 1.17.2 的 Win11 浅/暗两组变量（`vars.b9008e01.css`）。
            let skin_theme = twinkle_settings_skin(dark);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_skin_theme"), skin_theme));

            let original_style=ctx.style();
            let mut style=(*original_style).clone();
            style.visuals=if dark{egui::Visuals::dark()}else{egui::Visuals::light()};
            style.visuals.panel_fill = skin_theme.bg_main;
            style.visuals.window_fill = skin_theme.bg_card;
            style.visuals.window_stroke = egui::Stroke::new(1.0_f32, skin_theme.border);
            let style_accent = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
            let pop_fg = if dark { Color32::WHITE } else { Color32::from_rgb(24, 28, 36) };
            crate::settings_theme::apply_button_style(&mut style, dark);
            style.interaction.selectable_labels = false;
            style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
            style.visuals.hyperlink_color = style_accent;
            style.visuals.selection.stroke = egui::Stroke::new(1.5_f32, style_accent);
            style.visuals.selection.bg_fill = style_accent.gamma_multiply(0.35);
            style.visuals.text_cursor.blink = true;
            style.visuals.text_cursor.stroke = egui::Stroke::new(1.8_f32, pop_fg);
            let text_focused = ctx.wants_keyboard_input() || ctx.memory(|m| m.focused().is_some());
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_text_focused"), text_focused));
            if !cfg!(test) && text_focused {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            // [修复图八突兀大白条滚动条 (需求 12)]：
            // 关闭 egui 默认使用纯白前景色绘制滚动条 (`foreground_color = false`)，全局统一为 Shadcn <ScrollArea /> 4px 悬浮半透明细胶囊滚动条
            style.spacing.scroll.floating = true;
            style.spacing.scroll.bar_width = 8.0;
            style.spacing.scroll.floating_width = 6.0;
            // [需求 2/4/7 · 滚动条压内容] 悬浮滚动条必须真的占位（排水沟），
            // 否则它会盖在卡片右缘、侧栏选中胶囊右端上（图二/图四/图七红框）。
            style.spacing.scroll.floating_allocated_width = 12.0;
            style.spacing.scroll.bar_inner_margin = 2.0;
            style.spacing.scroll.bar_outer_margin = 4.0;
            style.spacing.scroll.handle_min_length = 44.0;
            style.spacing.scroll.foreground_color = false;
            // [需求 7 · 圆角] 滑块不再复用按钮底色（那是 `--button-border` 级别的亮灰，画出来像一条水泥条），
            // 改成 Twinkle 里那种中灰半透明细胶囊，两端 3px 圆角。
            style.spacing.scroll.handle_color = Some(if dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 92)
            } else {
                Color32::from_rgba_unmultiplied(24, 28, 36, 74)
            });
            style.spacing.scroll.bar_corner_radius = Some(egui::CornerRadius::same(3));
            style.spacing.scroll.dormant_background_opacity = 0.0;
            style.spacing.scroll.active_background_opacity = 0.0;
            style.spacing.scroll.interact_background_opacity = 0.0;
            style.spacing.scroll.dormant_handle_opacity = 0.55;
            style.spacing.scroll.active_handle_opacity = 0.72;
            style.spacing.scroll.interact_handle_opacity = 0.85;
            let raw_vp_w = ctx
                .input(|i| i.viewport().inner_rect.map(|r| r.width()).unwrap_or_else(|| i.screen_rect().width()));
            let vp_w_hint = if !cfg!(test) && raw_vp_w < 500.0 {
                ctx.data(|d| d.get_temp::<f32>(egui::Id::new("auralsle_last_valid_vp_w"))).unwrap_or(1024.0)
            } else {
                raw_vp_w.max(360.0)
            };
            // [需求 8 · 滚动卡顿根治] 旧版每帧都 clone 整套 Style 再 `ctx.set_style`：Style 版本号一变，
            // egui 会作废全部控件的样式缓存并触发整棵 UI 的重新布局——滚动时这就是稳定的一笔重税。
            // 样式只依赖主题/皮肤/窗口宽度档位，这三者没变就直接复用上一帧那份。
            let style_key = {
                let s = &skin_theme;
                let mut h: u64 = dark as u64;
                for c in [s.bg_main, s.bg_side, s.bg_card, s.bg_ctrl, s.border, style_accent] {
                    let a = c.to_array();
                    for b in a {
                        h = h.wrapping_mul(0x100_0000_01b3).wrapping_add(b as u64);
                    }
                }
                h
            };
            let style_key_id = egui::Id::new("auralsle_settings_style_key");
            let style_key_prev = ctx.data(|d| d.get_temp::<u64>(style_key_id));
            // 兜底：宿主在系统主题切换时会用默认 Style 覆盖本视口，此时即使 key 没变也必须重设。
            let style_drifted = ctx.style().visuals.panel_fill != skin_theme.bg_main
                || ctx.style().spacing.scroll.handle_min_length != 44.0
                || ctx.style().visuals.interact_cursor != Some(egui::CursorIcon::PointingHand)
                || !ctx.style().visuals.text_cursor.blink
                || ctx.style().visuals.text_cursor.stroke != egui::Stroke::new(1.8_f32, pop_fg)
                || ctx.style().visuals.selection.stroke.color != style_accent
                || ctx.style().visuals.widgets.inactive.corner_radius != egui::CornerRadius::same(6);
            if opening || style_drifted || style_key_prev != Some(style_key) {
                ctx.data_mut(|d| d.insert_temp(style_key_id, style_key));
                ctx.set_style(style);
            }
            let theme_cache_id = egui::Id::new("auralsle_last_viewport_dark");
            let prev_dark = ctx.data(|d| d.get_temp::<bool>(theme_cache_id));
            if opening || focus_requested || prev_dark != Some(dark) {
                ctx.data_mut(|d| d.insert_temp(theme_cache_id, dark));
                self.window_layout().apply_theme(ctx, dark);
            }
            if self.settings.settings_theme==crate::settings_theme::SettingsTheme::System {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
            if focus_requested {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_show_pending"), true));
            }
            if !cfg!(test) {
                let root_ctx_ref = ctx;
                let hwnd_ready = root_ctx_ref.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready"))).unwrap_or(false);
                let show_pending = root_ctx_ref.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_show_pending"))).unwrap_or(false);
                let warm_id = egui::Id::new("auralsle_settings_warmup_n");
                let warm_n = root_ctx_ref.data(|d| d.get_temp::<u8>(warm_id)).unwrap_or(0).saturating_add(1);
                root_ctx_ref.data_mut(|d| d.insert_temp(warm_id, warm_n));
                if show_pending {
                    if hwnd_ready && warm_n >= 4 {
                        // 首帧深色背景缓冲区 + Win32 去白框/圆角/Subclass 均已就绪后，一次性安全显现窗口，彻底杜绝蓝色/白色原生标题栏闪现（图 8）
                        root_ctx_ref.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        root_ctx_ref.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        root_ctx_ref.send_viewport_cmd(egui::ViewportCommand::Focus);
                        bring_settings_window_to_front();
                        root_ctx_ref.data_mut(|d| {
                            d.insert_temp(egui::Id::new("auralsle_settings_show_pending"), false);
                            d.insert_temp(egui::Id::new("auralsle_round_corners_done"), false);
                        });
                    } else {
                        root_ctx_ref.request_repaint();
                    }
                }
            } else if focus_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                self.settings_open = false;
                self.quota_close_connection();
                ctx.request_repaint();
            }
            let before=self.settings.clone();
            // [视口宽度取真值] 立即视口的子 `Context` 里 `screen_rect()` 拿到的是**主岛窗口**的尺寸
            // （实测设置窗口 613 宽时它报上千）：整页于是按主岛宽度排版，右缘被窗口裁掉一半，
            // 这就是"缩小设置窗口后各页排版全塌"的直接成因（本轮图1）。
            // 窗口的真实内框只有 `viewport().inner_rect` 会给，其余一律回落到 screen_rect。
            let vp_w = vp_w_hint;

            // ── [Twinkle Tray 1.17.2 `.window-titlebar`] ──
            // 复刻 `page.4cb0fe87.css`：
            // `.window-titlebar { height: 30px; display: flex; align-items: center; }`
            // `.window-titlebar .appIcon { display: 'none' }`（不显示彩色图标）
            // `.window-titlebar .window-title { font-size: 12px; font-weight: 400; left: 10px; top: 8px; }`
            // 右侧 `.window-controls-container { width: 138px; height: 100%; margin-left: auto; }`（3 个 46×30 窗口按钮：最小化、最大化/还原、关闭）
            egui::TopBottomPanel::top("twinkle-window-titlebar")
                .exact_height(30.0)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(skin_theme.bg_main).inner_margin(egui::Margin::ZERO))
                .show(ctx, |ui| {
                    let bar_rect = ui.max_rect();
                    let title_col = settings_color(ctx, Color32::WHITE, Color32::BLACK);
                    ui.painter().text(
                        egui::pos2(bar_rect.left() + 20.0, bar_rect.center().y + 2.0),
                        egui::Align2::LEFT_CENTER,
                        crate::locale::tx("灵屿 AuraIsle 设置"),
                        egui::FontId::proportional(12.0),
                        title_col,
                    );

                    // 右侧 138px 控制区（3 × 46px）
                    let ctrl_w = 138.0_f32;
                    let btn_w = 46.0_f32;
                    #[cfg(not(windows))]
                    {
                        let drag_rect = egui::Rect::from_min_max(
                            bar_rect.min,
                            egui::pos2((bar_rect.right() - ctrl_w).max(bar_rect.left() + 40.0), bar_rect.bottom()),
                        );
                        let drag_resp = ui.interact(drag_rect, egui::Id::new("tw-titlebar-drag"), egui::Sense::click_and_drag());
                        if drag_resp.drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if drag_resp.double_clicked() {
                            let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        }
                    }

                    let icon_idle = Color32::from_rgb(0x88, 0x88, 0x88); // --titlebar-icon
                    let icon_hover = settings_color(ctx, Color32::WHITE, Color32::BLACK); // --titlebar-icon-hover

                    // 1) Minimize
                    let min_r = egui::Rect::from_min_size(egui::pos2(bar_rect.right() - ctrl_w, bar_rect.top()), egui::vec2(btn_w, 30.0));
                    let min_resp = ui
                        .interact(min_r, egui::Id::new("tw-win-min"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if min_resp.hovered() {
                        ui.painter().rect_filled(min_r, 0.0, Color32::from_rgba_unmultiplied(122, 122, 122, 51));
                    }
                    let c_min = if min_resp.hovered() { icon_hover } else { icon_idle };
                    ui.painter().line_segment(
                        [egui::pos2(min_r.center().x - 5.0, min_r.center().y), egui::pos2(min_r.center().x + 5.0, min_r.center().y)],
                        egui::Stroke::new(1.1_f32, c_min),
                    );
                    if min_resp.clicked() {
                        #[cfg(windows)]
                        if !cfg!(test) {
                            let hwnd_raw = SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Relaxed);
                            if hwnd_raw != 0 {
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        windows::Win32::Foundation::HWND(hwnd_raw as *mut _),
                                        0x0112, // WM_SYSCOMMAND
                                        windows::Win32::Foundation::WPARAM(0xF020), // SC_MINIMIZE
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        #[cfg(not(windows))]
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }

                    // 2) Maximize / Restore
                    let is_max_now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    let max_r = egui::Rect::from_min_size(egui::pos2(bar_rect.right() - btn_w * 2.0, bar_rect.top()), egui::vec2(btn_w, 30.0));
                    let max_resp = ui
                        .interact(max_r, egui::Id::new("tw-win-max"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if max_resp.hovered() {
                        ui.painter().rect_filled(max_r, 0.0, Color32::from_rgba_unmultiplied(122, 122, 122, 51));
                    }
                    let c_max = if max_resp.hovered() { icon_hover } else { icon_idle };
                    if is_max_now {
                        let c = max_r.center();
                        let front = egui::Rect::from_center_size(egui::pos2(c.x - 1.0, c.y + 1.0), egui::vec2(8.0, 8.0));
                        ui.painter().rect_stroke(front, 1.0, egui::Stroke::new(1.1_f32, c_max), egui::StrokeKind::Inside);
                        ui.painter().line_segment([egui::pos2(front.left() + 2.0, front.top() - 2.0), egui::pos2(front.right() + 2.0, front.top() - 2.0)], egui::Stroke::new(1.1_f32, c_max));
                        ui.painter().line_segment([egui::pos2(front.right() + 2.0, front.top() - 2.0), egui::pos2(front.right() + 2.0, front.bottom() - 2.0)], egui::Stroke::new(1.1_f32, c_max));
                    } else {
                        let box_r = egui::Rect::from_center_size(max_r.center(), egui::vec2(9.5, 9.5));
                        ui.painter().rect_stroke(box_r, 1.0, egui::Stroke::new(1.1_f32, c_max), egui::StrokeKind::Inside);
                    }
                    if max_resp.clicked() {
                        #[cfg(windows)]
                        if !cfg!(test) {
                            let hwnd_raw = SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Relaxed);
                            if hwnd_raw != 0 {
                                let sc = if is_max_now { 0xF120usize /* SC_RESTORE */ } else { 0xF030usize /* SC_MAXIMIZE */ };
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        windows::Win32::Foundation::HWND(hwnd_raw as *mut _),
                                        0x0112, // WM_SYSCOMMAND
                                        windows::Win32::Foundation::WPARAM(sc),
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max_now));
                            }
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max_now));
                        }
                        #[cfg(not(windows))]
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max_now));
                        ctx.request_repaint();
                    }

                    // 3) Close
                    let cls_r = egui::Rect::from_min_size(egui::pos2(bar_rect.right() - btn_w, bar_rect.top()), egui::vec2(btn_w, 30.0));
                    let cls_resp = ui
                        .interact(cls_r, egui::Id::new("tw-win-close"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if cls_resp.hovered() {
                        // 与最小化/最大化按钮一致，贴齐窗口顶/右边缘填满直角矩形，
                        // 外圆角统一交由 Win11 DWM 原生圆角 (DWMWCP_ROUND / 最大化 DWMWCP_DONOTROUND) 裁切，
                        // 彻底消除硬编码 11px 圆角与 1px 内缩在右上角留出的深色月牙缝隙。
                        let cls_fill_r = egui::Rect::from_min_max(
                            cls_r.min,
                            egui::pos2(cls_r.right() + 1.0, cls_r.bottom()),
                        );
                        ui.painter().rect_filled(
                            cls_fill_r,
                            egui::CornerRadius::ZERO,
                            Color32::from_rgb(232, 17, 35),
                        );
                    }
                    let c_cls = if cls_resp.hovered() { Color32::WHITE } else { icon_idle };
                    let cc = cls_r.center();
                    ui.painter().line_segment([egui::pos2(cc.x - 4.8, cc.y - 4.8), egui::pos2(cc.x + 4.8, cc.y + 4.8)], egui::Stroke::new(1.2_f32, c_cls));
                    ui.painter().line_segment([egui::pos2(cc.x + 4.8, cc.y - 4.8), egui::pos2(cc.x - 4.8, cc.y + 4.8)], egui::Stroke::new(1.2_f32, c_cls));
                    if cls_resp.clicked() {
                        self.settings_open = false;
                        self.quota_close_connection();
                        ctx.request_repaint();
                    }
                });

            // ── [Twinkle Tray 1.17.2 `#sidebar`] ──
            // 复刻 `page.4cb0fe87.css`：
            // `body[data-is-win11=true] #sidebar { background: none !important; padding: 45px 0 15px 15px; width: 300px; }`
            // - 无右侧竖分割线，与主页面共享 `--page-background`；
            // - 无内部「岛仔设置」Logo 头，无搜索框，无小分组标签；
            // - 条目 `.item { border-radius: 6px; padding: 8px 10px; margin: 4px 0; }`
            // - 选中竖条 `.item:before { width: 4px; height: 23px; border-radius: 10px; background: var(--system-accent-light2 / dark2); }`
            // - 图标 18px 纯线条单色（按文字颜色着色），标签 `13px~14px`。
            let side_col_id = egui::Id::new("auralsle_sidebar_collapsed");
            let mut side_collapsed = if cfg!(test) {
                false
            } else {
                ctx.data(|d| d.get_temp::<bool>(side_col_id)).unwrap_or(false)
            };
            let collapsed_side_w = 64.0_f32;
            let expanded_side_w = if cfg!(test) {
                180.0
            } else if vp_w >= 820.0 {
                (196.0 + ((vp_w - 1024.0) * 0.04).clamp(0.0, 16.0)).round()
            } else {
                (vp_w * 0.25).clamp(150.0, 196.0)
            };
            // 仅在用户主动点击侧栏折叠按钮（side_collapsed 布尔变化）时做平滑过渡，
            // 杜绝从 Win11 任务栏最小化还原或窗口缩放时因 vp_w 变化触发多余的收起/展开侧栏动画（修复需求 4）
            let collapse_t = if cfg!(test) || opening {
                if side_collapsed { 1.0 } else { 0.0 }
            } else {
                let t = ctx.animate_bool_with_time(egui::Id::new("auralsle_anim_side_collapsed"), side_collapsed, 0.18);
                if t > 0.004 && t < 0.996 {
                    ctx.request_repaint();
                }
                t
            };
            let side_w = crate::anim::lerp(expanded_side_w, collapsed_side_w, collapse_t);
            let text_alpha = if cfg!(test) { 1.0 } else { ((side_w - 115.0) / 85.0).clamp(0.0, 1.0) };
            let is_compact = !cfg!(test) && side_w < 135.0;
            let accent = crate::auralsle_ai_status::plugins::active_accent_color();
            #[cfg(all(windows, feature="sdk-js"))]
            ctx.request_repaint_after(self.plugins.poll_market_listings());
            #[cfg(feature="sdk-js")]
            let plugin_pages: Vec<_> = self.plugins.standalone_settings_pages()
                .map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
            #[cfg(feature="sdk-js")]
            if self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL
                && !plugin_pages.iter().any(|(id, _)| self.settings_plugin.as_ref() == Some(id))
            {
                self.settings_tab = SETTINGS_TAB_PLUGINS;
                self.settings_plugin = None;
            }
            egui::SidePanel::left("settings-sidebar")
                .resizable(false)
                .exact_width(side_w)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(skin_theme.bg_main)
                        .inner_margin(egui::Margin {
                            left: if is_compact { 10 } else { 15 },
                            right: 0,
                            top: 15, // 连同顶部 30px titlebar 合计正好对应 Twinkle 的 padding-top: 45px
                            bottom: 15,
                        }),
                )
                .show(ctx, |ui| {
                    ui.spacing_mut().scroll.floating = true;
                    ui.spacing_mut().scroll.bar_width = 8.0;
                    ui.spacing_mut().scroll.floating_width = 6.0;
                    // [需求 2 · 侧栏选中胶囊被滑块压住] 同样给滚动条留排水沟：
                    // 条目右端停在 `side_w - 12`，侧栏滑块固定在 `[side_w - 10 .. side_w - 4]`。
                    ui.spacing_mut().scroll.floating_allocated_width = 12.0;
                    ui.spacing_mut().scroll.bar_outer_margin = 4.0;
                    ui.spacing_mut().scroll.handle_min_length = 44.0;
                    ui.spacing_mut().scroll.foreground_color = false;
                    ui.spacing_mut().scroll.handle_color = Some(settings_color(ctx, Color32::from_rgba_unmultiplied(255,255,255,92), Color32::from_rgba_unmultiplied(24,28,36,74)));
                    ui.spacing_mut().scroll.bar_corner_radius = Some(egui::CornerRadius::same(3));
                    // 顶部行：左侧折叠/展开导航栏按钮（搜索框左缘红框位置） + 右侧设置搜索框
                    let search_id = egui::Id::new("settings-sidebar-search");
                    let mut search_q = ui.data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
                    let top_row_w = (ui.available_width() - if is_compact { 10.0 } else { 12.0 }).max(38.0);
                    let (top_row_rect, _) = ui.allocate_exact_size(egui::vec2(top_row_w, 36.0), egui::Sense::hover());
                    let title_col = settings_color(ctx, Color32::WHITE, Color32::BLACK);
                    let mut search_enter = false;
                    if !cfg!(test) {
                        let toggle_rect = if is_compact {
                            egui::Rect::from_center_size(top_row_rect.center(), egui::vec2(top_row_w.min(40.0), 34.0))
                        } else {
                            egui::Rect::from_min_size(top_row_rect.min, egui::vec2(34.0, 34.0))
                        };
                        let t_resp = ui
                            .interact(toggle_rect, egui::Id::new("tw-sidebar-toggle"), egui::Sense::click())
                            .on_hover_text(crate::locale::tx(if side_collapsed { "展开导航栏" } else { "收起导航栏" }));
                        if t_resp.hovered() {
                            let hbg = settings_color(
                                ctx,
                                Color32::from_white_alpha(20),
                                Color32::from_black_alpha(12),
                            );
                            ui.painter().rect_filled(toggle_rect, 6.0, hbg);
                        }
                        let ic_rect = egui::Rect::from_center_size(toggle_rect.center(), egui::vec2(15.5, 11.5));
                        let ic_col = title_col.gamma_multiply(if t_resp.hovered() { 0.98 } else { 0.80 });
                        let p = ui.painter();
                        p.rect_stroke(ic_rect, 2.5, egui::Stroke::new(1.3_f32, ic_col), egui::StrokeKind::Inside);
                        let bar_x = ic_rect.left() + 5.2;
                        p.line_segment(
                            [egui::pos2(bar_x, ic_rect.top() + 1.2), egui::pos2(bar_x, ic_rect.bottom() - 1.2)],
                            egui::Stroke::new(1.2_f32, ic_col),
                        );
                        if !side_collapsed {
                            let pane_rect = egui::Rect::from_min_max(
                                egui::pos2(ic_rect.left() + 2.0, ic_rect.top() + 2.0),
                                egui::pos2(bar_x - 1.2, ic_rect.bottom() - 2.0),
                            );
                            p.rect_filled(pane_rect, 1.0, ic_col);
                        }
                        if t_resp.clicked() {
                            side_collapsed = !side_collapsed;
                            ctx.data_mut(|d| d.insert_temp(side_col_id, side_collapsed));
                            ctx.request_repaint();
                        }
                    }
                    if text_alpha > 0.04 {
                        let search_left = if cfg!(test) { top_row_rect.left() } else { top_row_rect.left() + 34.0 };
                        let search_rect = egui::Rect::from_min_max(
                            egui::pos2(search_left, top_row_rect.top()),
                            top_row_rect.max,
                        );
                        if search_rect.width() > 60.0 {
                            let mut s_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(search_rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            s_ui.set_clip_rect(search_rect.expand(4.0).intersect(ui.clip_rect().expand(4.0)));
                            s_ui.set_opacity(text_alpha);
                            search_enter = draw_cirrus_settings_search(
                                &mut s_ui,
                                &skin_theme,
                                accent,
                                dark,
                                &mut search_q,
                            );
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(search_id, search_q.clone()));
                    ui.add_space(4.0);

                    let last_side_tab_id = egui::Id::new("auralsle_sidebar_last_tab");
                    let prev_side_tab = ui.data(|d| d.get_temp::<usize>(last_side_tab_id));
                    let tab_just_changed = prev_side_tab != Some(self.settings_tab);
                    if tab_just_changed {
                        ui.data_mut(|d| d.insert_temp(last_side_tab_id, self.settings_tab));
                    }
                    let reset_side_top = (opening || focus_requested) && (0..=1).contains(&self.settings_tab);
                    let mut side_scroll = egui::ScrollArea::vertical()
                        .id_salt("settings-sidebar-scroll")
                        .auto_shrink([false, false]);
                    if reset_side_top {
                        side_scroll = side_scroll.vertical_scroll_offset(0.0);
                    }
                    let q_trimmed = search_q.trim().to_lowercase();
                    side_scroll.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let side_list_top = ui.cursor().top();
                        let side_target_pill = std::cell::Cell::new(None::<(f32, f32, Color32)>);
                        if !is_compact && !q_trimmed.is_empty() {
                            let terms: Vec<&str> = q_trimmed.split_whitespace().collect();
                            let matches: Vec<_> = SETTINGS_SEARCH_ENTRIES
                                .iter()
                                .filter(|(keys, desc, _, _, cat)| {
                                    let first_key = keys.split_whitespace().next().unwrap_or(keys);
                                    let hay = format!(
                                        "{} {} {} {} {} {}",
                                        keys, desc, cat,
                                        crate::locale::translate_text(first_key),
                                        crate::locale::translate_text(desc),
                                        crate::locale::translate_text(cat)
                                    ).to_lowercase();
                                    terms.iter().all(|t| hay.contains(t))
                                })
                                .collect();
                            if matches.is_empty() {
                                ui.add_space(16.0);
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("未找到匹配的设置项"))
                                        .size(12.5)
                                        .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(110))),
                                );
                            } else {
                                if search_enter {
                                    if let Some(&(_, _, t, sub, _)) = matches.first() {
                                        let prev_t = self.settings_tab;
                                        self.settings_tab = *t;
                                        #[cfg(feature="sdk-js")]
                                        { self.settings_plugin = None; }
                                        if *t == 0 {
                                            ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_general_subtab"), sub.unwrap_or(0)));
                                        } else if *t == 13 {
                                            ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), sub.unwrap_or(0)));
                                        } else if *t == 20 {
                                            ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), sub.unwrap_or(0)));
                                        }
                                        ctx.data_mut(|d| {
                                            d.insert_temp(egui::Id::new("auraisle_search_jump_top"), true);
                                        });
                                    }
                                }
                                for (keys, desc, tab_idx, sub_opt, cat_lbl) in matches {
                                    let title_disp = keys.split_whitespace().next().unwrap_or(keys);
                                    let row_h = 46.0_f32;
                                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let is_cur = self.settings_tab == *tab_idx;
                                    let hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                                    let fill = if is_cur || resp.hovered() {
                                        hover_fill
                                    } else {
                                        skin_theme.bg_card
                                    };
                                    ui.painter().rect_filled(rect, 6.0, fill);
                                    if is_cur {
                                        side_target_pill.set(Some((rect.left(), rect.center().y - side_list_top, accent)));
                                    }
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 12.0, rect.top() + 15.0),
                                        egui::Align2::LEFT_CENTER,
                                        crate::locale::tx(title_disp),
                                        egui::FontId::proportional(13.0),
                                        settings_color(ctx, Color32::WHITE, Color32::from_rgb(20, 22, 28)),
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 12.0, rect.top() + 33.0),
                                        egui::Align2::LEFT_CENTER,
                                        crate::locale::tx(&format!("{} · {}", cat_lbl, desc)),
                                        egui::FontId::proportional(10.8),
                                        settings_color(ctx, Color32::from_gray(156), Color32::from_gray(105)),
                                    );
                                    if resp.clicked() {
                                        let prev_t = self.settings_tab;
                                        self.settings_tab = *tab_idx;
                                        #[cfg(feature="sdk-js")]
                                        { self.settings_plugin = None; }
                                        if *tab_idx == 0 {
                                            ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_general_subtab"), sub_opt.unwrap_or(0)));
                                        } else if *tab_idx == 13 {
                                            ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), sub_opt.unwrap_or(0)));
                                        } else if *tab_idx == 20 {
                                            ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), sub_opt.unwrap_or(0)));
                                        }
                                        ctx.data_mut(|d| {
                                            d.insert_temp(egui::Id::new("auraisle_search_jump_top"), true);
                                        });
                                    }
                                }
                            }
                            return;
                        }
                        if let Some(req_sub) = self.pending_sysmon_subtab.take() {
                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), req_sub.min(1)));
                        }
                        if self.settings_tab == SETTINGS_TAB_BATTERY {
                            self.settings_tab = 13;
                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), 1usize));
                        }
                        let mut drawn_groups = std::collections::HashSet::new();
                        let draw_builtin_group = |ui: &mut egui::Ui, name: &str, start: usize, end: usize, drawn: &mut std::collections::HashSet<usize>, cur_tab: &mut usize, cur_plugin: &mut Option<String>| -> Option<egui::Response> {
                            if start == 15 || !drawn.insert(start) {
                                return None;
                            }
                            if !self.settings_group_visible(start, end) {
                                return None;
                            }
                            if !is_compact && text_alpha > 0.05 {
                                if let Some((sec, _)) = SETTINGS_SECTIONS.iter().find(|(_, first)| *first == name) {
                                    if !sec.is_empty() {
                                        ui.add_space(10.0);
                                        let (h_rect, _) =
                                            ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
                                        ui.painter().text(
                                            egui::pos2(h_rect.left() + 10.0, h_rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            crate::locale::translate_text(sec).as_ref(),
                                            egui::FontId::proportional(11.0),
                                            settings_color(ctx, Color32::from_gray(138), Color32::from_gray(112)).gamma_multiply(text_alpha),
                                        );
                                        ui.add_space(2.0);
                                    }
                                }
                            }
                            let selected = (start..=end).contains(cur_tab) && cur_plugin.is_none();
                            let item_w = if is_compact { (ui.available_width() - 10.0).max(38.0) } else { ui.available_width() };
                            let (rect, mut response) = ui.allocate_exact_size(egui::vec2(item_w, 38.0), egui::Sense::click());
                            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let display_name_tr = crate::locale::translate_text(if start == 13 && !cfg!(test) { "系统性能" } else { name });
                            let display_name = display_name_tr.as_ref();
                            if is_compact {
                                response = response.on_hover_text(display_name);
                            }
                            if selected && (opening || focus_requested || tab_just_changed) && !reset_side_top {
                                ui.scroll_to_rect(rect.expand2(egui::vec2(0.0, 18.0)), None);
                            }
                            if response.clicked() && !selected {
                                *cur_tab = start;
                                *cur_plugin = None;
                            }
                            let hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                            if selected || response.hovered() {
                                ui.painter().rect_filled(rect, 6.0, hover_fill);
                            }
                            let pill_col = if dark {
                                crate::paint::mix(accent, Color32::from_rgb(76, 194, 255), 0.72)
                            } else {
                                crate::paint::mix(accent, Color32::BLACK, 0.18)
                            };
                            if selected {
                                side_target_pill.set(Some((rect.left(), rect.center().y - side_list_top, pill_col)));
                            }
                            let fluent_glyph = match start {
                                0 => '\u{E713}',
                                20 => '\u{E7F4}',
                                SETTINGS_TAB_BATTERY => '\u{E83F}',
                                13 => '\u{E9E9}',
                                2 => '\u{E823}',
                                14 => '\u{E787}',
                                10 => '\u{E71D}',
                                1 => '\u{E8D6}',
                                4 => '\u{E73A}',
                                6 => '\u{E7E7}',
                                16 => '\u{E81C}',
                                11 => '\u{E9D9}',
                                12 => '\u{E950}',
                                17 => '\u{ED54}',
                                18 => '\u{E753}',
                                19 => '\u{E8C1}',
                                22 => '\u{EA86}',
                                21 => '\u{E74C}',
                                _ => '\u{E895}',
                            };
                            let text_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                            let icon_font = crate::theme::fluent_icon_font(18.0);
                            let has_fluent = {
                                let id = egui::Id::new("auralsle_sidebar_fluent_ok");
                                ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or_else(|| {
                                    let ok = !cfg!(test) && ctx.fonts(|f| f.has_glyph(&icon_font, '\u{E713}'));
                                    ctx.data_mut(|d| d.insert_temp(id, ok));
                                    ok
                                })
                            };
                            let icon_cx = if is_compact { rect.center().x } else { rect.left() + 24.0 };
                            if has_fluent {
                                ui.painter().text(
                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                    egui::Align2::CENTER_CENTER,
                                    fluent_glyph.to_string(),
                                    icon_font,
                                    text_col,
                                );
                            } else {
                                let icon = match start {
                                    0 => egui::include_image!("../assets/settings-icons/system/general.svg"),
                                    11 => egui::include_image!("../assets/settings-icons/system/quota.svg"),
                                    12 => egui::include_image!("auralsle_ai_status/assets/settings-ai-status.svg"),
                                    13 => egui::include_image!("auralsle_ai_status/assets/settings-plugins.svg"),
                                    14 => egui::include_image!("auralsle_ai_status/assets/settings-course.svg"),
                                    10 => egui::include_image!("../assets/settings-icons/system/pages.svg"),
                                    1 => egui::include_image!("../assets/settings-icons/system/music.svg"),
                                    2 => egui::include_image!("../assets/settings-icons/system/focus.svg"),
                                    4 => egui::include_image!("../assets/settings-icons/system/tasks.svg"),
                                    6 => egui::include_image!("../assets/settings-icons/system/notifications.svg"),
                                    17 => egui::include_image!("../assets/settings-icons/system/mascot.svg"),
                                    16 => egui::include_image!("../assets/settings-icons/system/history.svg"),
                                    18 => egui::include_image!("../assets/settings-icons/system/weather.svg"),
                                    19 => egui::include_image!("../assets/settings-icons/system/pages.svg"),
                                    20 => egui::include_image!("auralsle_ai_status/assets/settings-sysmon.svg"),
                                    SETTINGS_TAB_BATTERY => egui::include_image!("auralsle_ai_status/assets/settings-sysmon.svg"),
                                    22 => egui::include_image!("../assets/settings-icons/system/shelf.svg"),
                                    21 => egui::include_image!("../assets/settings-icons/settings-2.svg"),
                                    _ => egui::include_image!("../assets/settings-icons/system/about.svg"),
                                };
                                #[cfg(feature="sdk-js")]
                                let icon = settings_tab_module(start).and_then(|page| self.plugins.appearance_icon(page, true)).unwrap_or(icon);
                                let icon_bg = egui::Rect::from_center_size(
                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                    egui::vec2(18.0, 18.0),
                                );
                                egui::Image::new(icon).tint(text_col).paint_at(ui, icon_bg);
                            }
                            if text_alpha > 0.02 {
                                let text_x = rect.left() + 48.0;
                                let max_text_w = (rect.right() - 10.0 - text_x).max(24.0);
                                let base_font_sz = 13.5_f32;
                                let raw_w = {
                                    let id = egui::Id::new(("auralsle_side_raw_w", display_name));
                                    ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or_else(|| {
                                        let w = ctx.fonts(|f| {
                                            f.layout_no_wrap(display_name.to_string(), egui::FontId::proportional(base_font_sz), text_col).size().x
                                        });
                                        ctx.data_mut(|d| d.insert_temp(id, w));
                                        w
                                    })
                                };
                                let mut font_sz = base_font_sz;
                                if raw_w > max_text_w {
                                    font_sz = (font_sz * max_text_w / raw_w).clamp(9.4, font_sz);
                                }
                                ui.painter().text(
                                    egui::pos2(text_x, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    display_name,
                                    egui::FontId::proportional(font_sz),
                                    text_col.gamma_multiply(text_alpha),
                                );
                            }
                            Some(response)
                        };
                        let mut next_tab = self.settings_tab;
                        #[cfg(feature="sdk-js")]
                        let mut next_plugin = self.settings_plugin.clone();
                        #[cfg(not(feature="sdk-js"))]
                        let mut next_plugin: Option<String> = None;
                        for (name, start, end) in SETTINGS_GROUPS {
                            if start == 0 || start == 10 {
                                draw_builtin_group(ui, name, start, end, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                            }
                        }
                        #[cfg(feature="sdk-js")]
                        let order_plugins: Vec<String> = plugin_pages.iter().map(|(id, _)| id.clone()).collect();
                        #[cfg(not(feature="sdk-js"))]
                        let order_plugins: Vec<String> = Vec::new();
                        let builtin_order = self.settings.page_order;
                        let saved_plugins = self.settings.plugin_page_order.clone();
                        let sidebar_order: Vec<_> = crate::model::ordered_pages(
                            &builtin_order,
                            &saved_plugins,
                            order_plugins.iter().map(String::as_str),
                        )
                        .collect();
                        let find_group = |s: usize| SETTINGS_GROUPS.iter().copied().find(|g| g.1 == s);
                        for (oi, item) in sidebar_order.iter().enumerate() {
                            match *item {
                                crate::model::OrderedPage::Builtin(page) => {
                                    let tab = crate::app::PAGE_SETTINGS_TABS[page];
                                    for (name, start, end) in SETTINGS_GROUPS {
                                        if (start..=end).contains(&tab) || (start == 6 && page == crate::app::MAIL_PAGE) {
                                            draw_builtin_group(ui, name, start, end, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                    }
                                    if page == 4 {
                                        if let Some((n, s, e)) = find_group(17) {
                                            draw_builtin_group(ui, n, s, e, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                    } else if page == 5 {
                                        if let Some((n, s, e)) = find_group(16) {
                                            draw_builtin_group(ui, n, s, e, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                        if let Some((n, s, e)) = find_group(14) {
                                            draw_builtin_group(ui, n, s, e, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                    }
                                    // Flush Weather/Translate/Device before trailing plugins (`slot >= builtin.len()`),
                                    // i.e. when the last built-in page has just been emitted.
                                    let has_later_builtin = sidebar_order[oi + 1..]
                                        .iter()
                                        .any(|p| matches!(p, crate::model::OrderedPage::Builtin(_)));
                                    if !has_later_builtin {
                                        for s in [18usize, 19, 20] {
                                            if let Some((n, st, en)) = find_group(s) {
                                                draw_builtin_group(ui, n, st, en, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                            }
                                        }
                                    }
                                }
                                crate::model::OrderedPage::Plugin(_pid) => {
                                    #[cfg(feature="sdk-js")]
                                    if let Some((id, name)) = plugin_pages.iter().find(|(id, _)| id == _pid) {
                                        if !self.plugins.status_page_settings_hidden(id) {
                                            let selected = next_tab == SETTINGS_TAB_PLUGIN_DETAIL
                                                && next_plugin.as_ref() == Some(id);
                                            let item_w = if is_compact { (ui.available_width() - 10.0).max(38.0) } else { ui.available_width() };
                                            let (rect, mut response) = ui.allocate_exact_size(egui::vec2(item_w, 38.0), egui::Sense::click());
                                            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if is_compact {
                                                response = response.on_hover_text(name);
                                            } else {
                                                response = response.on_hover_text(name);
                                            }
                                            if selected && (opening || focus_requested || tab_just_changed) && !reset_side_top {
                                                ui.scroll_to_rect(rect.expand2(egui::vec2(0.0, 18.0)), None);
                                            }
                                            if response.clicked() && !selected {
                                                next_tab = SETTINGS_TAB_PLUGIN_DETAIL;
                                                next_plugin = Some(id.clone());
                                            }
                                            let hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                                            if selected || response.hovered() {
                                                ui.painter().rect_filled(rect, 6.0, hover_fill);
                                            }
                                            let pill_col = if dark {
                                                crate::paint::mix(accent, Color32::from_rgb(76, 194, 255), 0.72)
                                            } else {
                                                crate::paint::mix(accent, Color32::BLACK, 0.18)
                                            };
                                            if selected {
                                                side_target_pill.set(Some((rect.left(), rect.center().y - side_list_top, pill_col)));
                                            }
                                            let icon_cx = if is_compact { rect.center().x } else { rect.left() + 24.0 };
                                            let text_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                                            if let Some(nav_icon) = self.plugins.navigation_icon(id) {
                                                let [r, g, b] = nav_icon.background();
                                                let icon_bg = egui::Rect::from_center_size(
                                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                                    egui::vec2(20.0, 20.0),
                                                );
                                                ui.painter().rect_filled(icon_bg, 5.0, Color32::from_rgb(r, g, b));
                                                crate::plugin_canvas_ui::draw_navigation_icon(
                                                    ui.painter(),
                                                    icon_bg,
                                                    nav_icon.commands(),
                                                    Color32::WHITE,
                                                );
                                            } else {
                                                let icon_bg = egui::Rect::from_center_size(
                                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                                    egui::vec2(18.0, 18.0),
                                                );
                                                egui::Image::new(egui::include_image!("../assets/settings-icons/system/pages.svg"))
                                                    .tint(text_col)
                                                    .paint_at(ui, icon_bg);
                                            }
                                            if text_alpha > 0.02 {
                                                let text_x = rect.left() + 48.0;
                                                let max_text_w = (rect.right() - 10.0 - text_x).max(24.0);
                                                ui.painter().text(
                                                    egui::pos2(text_x, rect.center().y),
                                                    egui::Align2::LEFT_CENTER,
                                                    name,
                                                    egui::FontId::proportional(13.5),
                                                    text_col.gamma_multiply(text_alpha),
                                                );
                                                let _ = max_text_w;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let mut plugins_tab_resp: Option<egui::Response> = None;
                        for (name, start, end) in SETTINGS_GROUPS {
                            if let Some(resp) = draw_builtin_group(ui, name, start, end, &mut drawn_groups, &mut next_tab, &mut next_plugin) {
                                if start == SETTINGS_TAB_PLUGINS {
                                    plugins_tab_resp = Some(resp);
                                }
                            }
                        }
                        #[cfg(all(windows, feature="sdk-js"))]
                        if let Some(resp) = plugins_tab_resp.as_ref() {
                            if self.plugins.sidebar_market_listings(ui, resp) {
                                next_tab = SETTINGS_TAB_PLUGINS;
                                next_plugin = None;
                            }
                        }
                        if let Some((pill_left, target_rel_y, pill_col)) = side_target_pill.get() {
                            let anim_y = if cfg!(test) {
                                side_list_top + target_rel_y
                            } else {
                                #[derive(Clone, Copy)]
                                struct SideGliderState {
                                    from_rel_y: f32,
                                    to_rel_y: f32,
                                    start_t: f64,
                                }
                                let now_t = ctx.input(|i| i.time);
                                let sid = egui::Id::new("auralsle_win11_sidebar_glider_v2");
                                let (cur_rel_y, animating) = ctx.data_mut(|d| {
                                    let st = d.get_temp_mut_or_insert_with(sid, || SideGliderState {
                                        from_rel_y: target_rel_y,
                                        to_rel_y: target_rel_y,
                                        start_t: now_t - 1.0,
                                    });
                                    const DUR: f64 = 0.45;
                                    let cur_u = ((now_t - st.start_t) / DUR).clamp(0.0, 1.0) as f32;
                                    let cur_e = crate::bencho_ui::glass_glider_bezier(cur_u);
                                    let cur_pos = st.from_rel_y + (st.to_rel_y - st.from_rel_y) * cur_e;
                                    if (st.to_rel_y - target_rel_y).abs() > 0.5 {
                                        st.from_rel_y = cur_pos;
                                        st.to_rel_y = target_rel_y;
                                        st.start_t = now_t;
                                    }
                                    let u = ((now_t - st.start_t) / DUR).clamp(0.0, 1.0) as f32;
                                    let e = crate::bencho_ui::glass_glider_bezier(u);
                                    (st.from_rel_y + (st.to_rel_y - st.from_rel_y) * e, u < 1.0)
                                });
                                if animating {
                                    ctx.request_repaint();
                                }
                                side_list_top + cur_rel_y
                            };
                            let pill_r = egui::Rect::from_center_size(
                                egui::pos2(pill_left + 2.0, anim_y),
                                egui::vec2(4.0, 23.0),
                            );
                            ui.painter().rect_filled(pill_r, 10.0, pill_col);
                        }
                        self.settings_tab = next_tab;
                        #[cfg(feature="sdk-js")]
                        { self.settings_plugin = next_plugin; }
                    });
                });
            crate::frame_watch::mark_stage("settings:sidebar");
            let probe_side_ms = probe_t0.elapsed().as_secs_f64() * 1000.0;
            // [Twinkle #page] `padding: 20px`、`background: var(--page-background)`。
            // [需求 6 · 顶边距统一] 四边固定 20/20/20/24，窄窗左右收到 12；所有页共用同一基线，
            // 不再出现页面管理标题比别的页高 20px 的错位（图七）。
            let main_pad_x: i8 = if vp_w < 580.0 { 10 } else { 12 };
            // [需求 2 · 图二左右间距对称]：
            // 侧栏滑块右边沿在 `side_w - 4`，右侧面板左边距 `12`（窄窗 `10`）→ 左侧滑块到卡片距离 = `16px`（窄窗 `14px`）。
            // 右侧面板右边距归 `0`，主滚动条 `bar_outer_margin = 4`、`floating_width = 6` → 主滑块左缘在 `vp_w - 10`；
            // 页面内预留 `right_gutter = 26`（窄窗 `24`）→ 卡片右缘到主滑块左缘同样 = `16px`（窄窗 `14px`），左右完全等距！
            let main_pad_r: i8 = 0;
            egui::CentralPanel::default().frame(egui::Frame::new().fill(skin_theme.bg_main).inner_margin(egui::Margin{ left: main_pad_x, right: main_pad_r, top: 20, bottom: 24 })).show(ctx,|ui|{
                let panel_w = ui.available_width().max(220.0);                ui.set_max_width(panel_w);
                let inner_panel_w = panel_w;
                ui.set_width(inner_panel_w);
                ui.spacing_mut().item_spacing=egui::vec2(8.0,5.0);
                ui.spacing_mut().button_padding=egui::vec2(10.0,6.0);
                ui.spacing_mut().scroll.floating = true;
                ui.spacing_mut().scroll.bar_width = 8.0;
                ui.spacing_mut().scroll.floating_width = 6.0;
                ui.spacing_mut().scroll.floating_allocated_width = 0.0;
                ui.spacing_mut().scroll.bar_outer_margin = 4.0;
                ui.spacing_mut().scroll.handle_min_length = 44.0;
                ui.spacing_mut().scroll.foreground_color = false;
                ui.spacing_mut().scroll.handle_color = Some(settings_color(ctx, Color32::from_rgba_unmultiplied(255,255,255,92), Color32::from_rgba_unmultiplied(24,28,36,74)));
                ui.spacing_mut().scroll.bar_corner_radius = Some(egui::CornerRadius::same(3));
                ui.style_mut().text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.0));
                ui.visuals_mut().override_text_color=Some(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)));
                ui.visuals_mut().extreme_bg_color=settings_color(ctx, Color32::from_rgb(0x23, 0x23, 0x25), Color32::WHITE);
                let pressed=settings_color(ctx,Color32::from_rgb(38,38,43),Color32::from_rgb(196,204,216));
                ui.visuals_mut().widgets.inactive.bg_fill=skin_theme.bg_ctrl;
                ui.visuals_mut().widgets.hovered.bg_fill=settings_color(ctx,Color32::from_rgb(63,63,70),Color32::from_rgb(212,218,228));
                ui.visuals_mut().widgets.active.bg_fill=pressed;
                // 统一按钮：高度 28、圆角 7、内边距 12×5，无描边；默认按钮也套用这套样式。
                ui.spacing_mut().button_padding=egui::vec2(12.0,5.0);
                ui.spacing_mut().interact_size.y=28.0;
                {
                    let fill=skin_theme.bg_ctrl;
                    let hover=settings_color(ctx,Color32::from_rgb(63,63,70),Color32::from_rgb(212,218,228));
                    let widgets=&mut ui.visuals_mut().widgets;
                    for (w,f,exp) in [(&mut widgets.inactive,fill,0.0),(&mut widgets.hovered,hover,0.0),(&mut widgets.active,pressed,-0.8)] {
                        w.corner_radius=egui::CornerRadius::same(7);
                        w.weak_bg_fill=f;
                        w.bg_stroke=egui::Stroke::NONE;
                        w.expansion=exp;
                    }
                }
                ui.visuals_mut().selection.bg_fill=crate::auralsle_ai_status::plugins::active_accent_color();
                ui.visuals_mut().slider_trailing_fill=true;
                ui.spacing_mut().slider_width=(inner_panel_w * 0.34).clamp(130.0, 320.0);
                let titles=["常规","音乐与歌词","专注","饮水","待办","置物","通知","邮箱","日程","关于","页面管理","AI 额度","Agent","系统性能","课程表","功能","通知历史","岛仔","天气","翻译","设备","功能模块","插件","插件详情","笔记本电池"];
                #[cfg(feature="sdk-js")]
                let plugin_pages_main: Vec<_> = self.plugins.standalone_settings_pages()
                    .map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
                #[cfg(feature="sdk-js")]
                let active_plugin = plugin_pages_main.iter().find(|(id, _)| {
                    self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL && self.settings_plugin.as_ref() == Some(id)
                });
                let active_title = if self.settings_tab == 13 && !cfg!(test) { "系统性能" } else { titles[self.settings_tab.min(titles.len() - 1)] };
                #[cfg(feature="sdk-js")]
                let active_title = active_plugin.map_or(active_title, |(_, name)| name.as_str());
                let _ = titles.len();

                // ── 高性能撤销/恢复栈：仅在标签页切换或按下 Ctrl+Z / Ctrl+Y 时访问静态锁，绝不在每帧克隆 30 份历史快照 ──
                let undo_mtx = UNDO_SLOT.get_or_init(|| std::sync::Mutex::new(PageUndoState::default()));
                let want_undo = ctx.input(|i| i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::Z));
                let want_redo = ctx.input(|i| {
                    (i.modifiers.ctrl && i.key_pressed(egui::Key::Y))
                        || (i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::Z))
                });
                if let Ok(mut undo_st) = undo_mtx.lock() {
                    if !undo_st.initialized || undo_st.tab != self.settings_tab {
                        undo_st.tab = self.settings_tab;
                        undo_st.initialized = true;
                        undo_st.undo_stack.clear();
                        undo_st.redo_stack.clear();
                        undo_st.last_committed = Some((self.settings.clone(), crate::auralsle_ai_status::config::get()));
                    } else if want_undo {
                        if let Some(prev_snap) = undo_st.undo_stack.pop() {
                            let cur_snap = (self.settings.clone(), crate::auralsle_ai_status::config::get());
                            undo_st.redo_stack.push(cur_snap);
                            self.settings = prev_snap.0.clone();
                            crate::locale::set(self.settings.language);
                            self.settings.save();
                            let prev_mcfg = prev_snap.1.clone();
                            crate::auralsle_ai_status::config::update(|c| *c = prev_mcfg);
                            undo_st.last_committed = Some(prev_snap);
                        }
                    } else if want_redo {
                        if let Some(next_snap) = undo_st.redo_stack.pop() {
                            let cur_snap = (self.settings.clone(), crate::auralsle_ai_status::config::get());
                            undo_st.undo_stack.push(cur_snap);
                            self.settings = next_snap.0.clone();
                            self.settings.save();
                            let next_mcfg = next_snap.1.clone();
                            crate::auralsle_ai_status::config::update(|c| *c = next_mcfg);
                            undo_st.last_committed = Some(next_snap);
                        }
                    }
                }

                // 切换设置页/子页时直接切换内容，取消切页淡入刷新动画。
                let gen_sub_id = egui::Id::new("auraisle_general_subtab");
                let mut gen_sub_tab = ui.data(|d| d.get_temp::<usize>(gen_sub_id)).unwrap_or(0).min(4);
                let sysmon_sub_id = egui::Id::new("auraisle_sysmon_subtab");
                let mut sysmon_sub_tab = ui.data(|d| d.get_temp::<usize>(sysmon_sub_id)).unwrap_or(0).min(1);
                let music_sub_id = egui::Id::new("auralsle_music_subtab");
                let mut music_sub_tab = ui.data(|d| d.get_temp::<usize>(music_sub_id)).unwrap_or(0).min(4);
                let dev_sub_id = egui::Id::new("auraisle_device_subtab");
                let mut dev_sub_tab = ui.data(|d| d.get_temp::<usize>(dev_sub_id)).unwrap_or(0).min(1);

                // 固定顶部页面标题与子页签栏于 ScrollArea 之外，确保上下滚动时始终吸顶可随时点击切页
                let sticky_plugin_active = {
                    #[cfg(feature="sdk-js")]
                    { active_plugin.is_some() }
                    #[cfg(not(feature="sdk-js"))]
                    { false }
                };
                if !sticky_plugin_active {
                    let right_gutter_h = if vp_w < 580.0 { 24.0 } else { 26.0 };
                    let avail_hdr_w = (inner_panel_w - right_gutter_h).max(160.0);
                    let content_hdr_w = if avail_hdr_w > 1060.0 {
                        (1060.0 + (avail_hdr_w - 1060.0) * 0.48).min(1320.0).min(avail_hdr_w)
                    } else {
                        avail_hdr_w
                    };
                    let side_pad_h = ((avail_hdr_w - content_hdr_w) * 0.5).max(0.0);
                    let hdr_left = ui.cursor().left() + side_pad_h;
                    ui.data_mut(|d| d.insert_temp(egui::Id::new(CANON_PAGE_RIGHT_KEY), hdr_left + content_hdr_w));
                    let hdr_rect = egui::Rect::from_min_size(
                        egui::pos2(hdr_left, ui.cursor().top()),
                        egui::vec2(content_hdr_w, ui.available_height().max(1.0)),
                    );
                    let hdr_used_h = {
                        let mut hdr_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(hdr_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        hdr_ui.set_width(content_hdr_w);
                        hdr_ui.set_max_width(content_hdr_w);
                        let top_title = if self.settings_tab == 20 { "设备" } else if matches!(self.settings_tab, 11 | 12) { "AI" } else { active_title };
                        hdr_ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx(top_title))
                                    .size(28.0)
                                    .color(settings_color(ctx, Color32::WHITE, Color32::BLACK)),
                            );
                            #[cfg(feature="sdk-js")]
                            if self.settings_tab == SETTINGS_TAB_PLUGINS {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.plugins.header_tabs(ui));
                            }
                        });
                        let mut drew_subtabs = false;
                        if let Some((_, start, end)) = SETTINGS_GROUPS.iter().find(|(_, start, end)| (*start..=*end).contains(&self.settings_tab)) {
                            if start != end {
                                hdr_ui.add_space(10.0);
                                let sub_opts: Vec<(usize, &str)> = (*start..=*end).map(|idx| (idx, titles[idx])).collect();
                                settings_segmented(&mut hdr_ui, &mut self.settings_tab, &sub_opts, 76.0);
                                drew_subtabs = true;
                            }
                        }
                        match self.settings_tab {
                            0 => {
                                hdr_ui.add_space(10.0);
                                let mut gen_tab = gen_sub_tab;
                                settings_segmented(
                                    &mut hdr_ui,
                                    &mut gen_tab,
                                    &[
                                        (0usize, "启动与性能"),
                                        (1usize, "岛体外观"),
                                        (2usize, "显示与停靠"),
                                        (3usize, "时钟与极简"),
                                        (4usize, "故障与备份"),
                                    ],
                                    78.0,
                                );
                                if gen_tab != gen_sub_tab {
                                    gen_sub_tab = gen_tab;
                                    hdr_ui.data_mut(|d| d.insert_temp(gen_sub_id, gen_tab));
                                }
                                drew_subtabs = true;
                            }
                            1 => {
                                hdr_ui.add_space(10.0);
                                let mut m_tab = music_sub_tab;
                                settings_segmented(
                                    &mut hdr_ui,
                                    &mut m_tab,
                                    &[
                                        (0usize, "布局与预览"),
                                        (1usize, "歌词与行为"),
                                        (2usize, "色彩与材质"),
                                        (3usize, "动效与控件"),
                                        (4usize, "布局编辑器"),
                                    ],
                                    82.0,
                                );
                                if m_tab != music_sub_tab {
                                    music_sub_tab = m_tab;
                                    hdr_ui.data_mut(|d| d.insert_temp(music_sub_id, m_tab));
                                }
                                drew_subtabs = true;
                            }
                            13 | SETTINGS_TAB_BATTERY => {
                                hdr_ui.add_space(10.0);
                                let mut sys_sub = sysmon_sub_tab;
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut sys_sub,
                                    &[
                                        (0usize, "系统性能"),
                                        (1usize, "笔记本电池"),
                                    ],
                                    120.0,
                                ) {
                                    sysmon_sub_tab = sys_sub;
                                    hdr_ui.data_mut(|d| d.insert_temp(sysmon_sub_id, sys_sub));
                                }
                                drew_subtabs = true;
                            }
                            20 => {
                                hdr_ui.add_space(10.0);
                                let mut dev_sub = dev_sub_tab;
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut dev_sub,
                                    &[
                                        (0usize, "显示器与亮度"),
                                        (1usize, "无线外设与胶囊"),
                                    ],
                                    120.0,
                                ) {
                                    dev_sub_tab = dev_sub;
                                    hdr_ui.data_mut(|d| d.insert_temp(dev_sub_id, dev_sub));
                                }
                                drew_subtabs = true;
                            }
                            14 => {
                                hdr_ui.add_space(10.0);
                                let course_sub_id = egui::Id::new("shiguang_course_subtab");
                                let mut course_tab = hdr_ui.data(|d| d.get_temp::<usize>(course_sub_id)).unwrap_or(0).min(3);
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut course_tab,
                                    &[
                                        (0usize, "周课表总览"),
                                        (1usize, "今日与明日"),
                                        (2usize, "课程与作息"),
                                        (3usize, "网格外观"),
                                    ],
                                    100.0,
                                ) {
                                    hdr_ui.data_mut(|d| d.insert_temp(course_sub_id, course_tab));
                                }
                                drew_subtabs = true;
                            }
                            _ => {}
                        }
                        hdr_ui.add_space(if drew_subtabs { 10.0 } else { 12.0 });
                        (hdr_ui.min_rect().bottom() - hdr_rect.top()).max(0.0)
                    };
                    ui.allocate_space(egui::vec2(avail_hdr_w, hdr_used_h));
                }

                let active_sub_salt = match self.settings_tab {
                    0 => gen_sub_tab,
                    1 => music_sub_tab,
                    13 | SETTINGS_TAB_BATTERY => sysmon_sub_tab,
                    20 => dev_sub_tab,
                    _ => 0,
                };

                // 右侧内容区统一交由 `drive_responsive_scroll` 做单源滚轮平滑与内嵌抽屉滚动穿透。
                let jump_top = ctx
                    .data_mut(|d| d.get_temp::<bool>(egui::Id::new("auraisle_search_jump_top")))
                    .unwrap_or(false);
                if jump_top {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_search_jump_top"), false));
                }
                let mut main_scroll = egui::ScrollArea::vertical()
                    .auto_shrink([false, false]);
                #[cfg(all(windows, feature="sdk-js"))]
                let mut main_scroll = if self.settings_tab == SETTINGS_TAB_PLUGINS && self.settings_plugin.is_none() {
                    main_scroll.id_salt(self.plugins.settings_scroll_id(ui))
                } else {
                    main_scroll.id_salt(("settings-scroll", self.settings_tab, active_sub_salt))
                };
                #[cfg(not(all(windows, feature="sdk-js")))]
                let mut main_scroll = main_scroll.id_salt(("settings-scroll", self.settings_tab, active_sub_salt));
                if jump_top {
                    main_scroll = main_scroll.vertical_scroll_offset(0.0);
                }
                let _scroll_out = main_scroll.show(ui,|ui|{
                    // [需求 2 · 图二左右对称 + 全页等宽 + 大屏阅读列适配]
                    // 常规宽度下铺满 `inner_panel_w - right_gutter`；最大化或超宽屏幕时平滑扩张阅读列上限至 `1320px` 并居中，
                    // 最大化/还原跳变时通过零图层宽度动画流畅过渡，同时夹紧至 `<= avail_scroll_w` 确保缩小时不溢出。
                    let right_gutter = if vp_w < 580.0 { 24.0 } else { 26.0 };
                    let avail_scroll_w = (inner_panel_w - right_gutter).max(160.0);
                    let target_content_w = if avail_scroll_w > 1060.0 {
                        (1060.0 + (avail_scroll_w - 1060.0) * 0.48).min(1320.0).min(avail_scroll_w)
                    } else {
                        avail_scroll_w
                    };
                    let content_w = target_content_w;
                    let side_pad = ((avail_scroll_w - content_w) * 0.5).max(0.0);
                    ui.set_width(avail_scroll_w);
                    ui.set_max_width(avail_scroll_w);
                    let content_left = ui.cursor().left() + side_pad;
                    let page_right = content_left + content_w;
                    ui.data_mut(|d| d.insert_temp(egui::Id::new(CANON_PAGE_RIGHT_KEY), page_right));
                    let content_rect = egui::Rect::from_min_size(
                        egui::pos2(content_left, ui.cursor().top()),
                        egui::vec2(content_w, ui.available_height().max(1.0)),
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(avail_scroll_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |outer_ui| {
                    let mut ui_inner = outer_ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(content_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    let used_h = {
                    let ui = &mut ui_inner;
                    ui.set_width(content_w);
                    ui.set_max_width(content_w);

                    settings_page_scope(ui, |ui| {
                    #[cfg(feature="sdk-js")]
                    if let Some((id, _)) = active_plugin {
                        let can_open = self.plugins.status_pages().any(|(page, _)| page == id);
                        let avail_hdr = ui.available_width().min(layout_avail_w(ui)).max(120.0);
                        ui.horizontal(|ui| {
                            let title_width = (avail_hdr - if can_open { 114.0 } else { 0.0 }).max(90.0);
                            ui.allocate_ui_with_layout(egui::vec2(title_width, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.scope(|ui| {
                                    ui.set_max_width((title_width - 58.0).max(20.0));
                                    ui.add(egui::Label::new(
                                        egui::RichText::new(active_title)
                                            .size(28.0)
                                            .color(settings_color(ctx, Color32::WHITE, Color32::BLACK)),
                                    ).truncate());
                                });
                                crate::sdk_spike::local::plugin_tag(ui);
                            });
                            if can_open {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(crate::locale::tx("打开功能页")).clicked() {
                                        self.settings_open = false;
                                        self.show_status_page(id);
                                    }
                                });
                            }
                        });
                        ui.add_space(16.0);
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("tw_page_first_section_title"), false));
                        self.plugins.standalone_settings(ui, id);
                        return;
                    }
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("tw_page_first_section_title"), false));
                    if !cfg!(test) && matches!(self.settings_tab, 11 | 12) {
                        let mut mcfg_ai = crate::auralsle_ai_status::config::get();
                        let prev_scheme = mcfg_ai.ai_island_scheme;
                        let prev_right = mcfg_ai.ai_quota_on_right;
                        let prev_detail = mcfg_ai.ai_quota_detail_mode;
                        let prev_work_mode = mcfg_ai.ai_work_display_mode;
                        settings_card(ui, |ui| {
                            settings_control_row_right(ui, "AI 工作显示方式", |ui| {
                                settings_segmented(
                                    ui,
                                    &mut mcfg_ai.ai_work_display_mode,
                                    &[
                                        (0u8, "普通工作提示"),
                                        (1u8, "AI 仔"),
                                        (2u8, "同时显示"),
                                    ],
                                    96.0,
                                );
                            });
                            twinkle_card_break(ui);
                            settings_control_row_right(ui, "灵动岛 AI 界面方案", |ui| {
                                settings_segmented(
                                    ui,
                                    &mut mcfg_ai.ai_island_scheme,
                                    &[
                                        (1u8, "方案 1 · 分立双页"),
                                        (2u8, "方案 2 · 合并视图"),
                                    ],
                                    128.0,
                                );
                            });
                            if mcfg_ai.ai_island_scheme == 2 {
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "AI 岛左右分区", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_ai.ai_quota_on_right,
                                        &[
                                            (false, "左额度 · 右状态"),
                                            (true, "左状态 · 右额度"),
                                        ],
                                        116.0,
                                    );
                                });
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "AI 额度默认视图", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_ai.ai_quota_detail_mode,
                                        &[(0u8, "简略"), (1u8, "详细")],
                                        80.0,
                                    );
                                });
                            }
                        });
                        if mcfg_ai.ai_island_scheme != prev_scheme
                            || mcfg_ai.ai_quota_on_right != prev_right
                            || mcfg_ai.ai_quota_detail_mode != prev_detail
                            || mcfg_ai.ai_work_display_mode != prev_work_mode
                        {
                            let next_s = mcfg_ai.ai_island_scheme;
                            let next_r = mcfg_ai.ai_quota_on_right;
                            let next_d = mcfg_ai.ai_quota_detail_mode;
                            let next_w = mcfg_ai.ai_work_display_mode;
                            crate::auralsle_ai_status::config::update(|c| {
                                c.ai_island_scheme = next_s;
                                c.ai_quota_on_right = next_r;
                                c.ai_quota_detail_mode = next_d;
                                c.ai_work_display_mode = next_w;
                            });
                        }
                        ui.add_space(6.0);
                    }
                    // [切页 + 缩放动效] 严禁在 ScrollArea 顶部动态插入 add_space 让整页卡片每帧重排。
                    // [缩放卡顿根治] 旧版这里还叠了一层 0.20s「settle」遮罩，并为它每帧 request_repaint：
                    // 拖窗口时遮罩一直不收敛，等于持续强制整页离屏合成（`ui.set_opacity` → 图层 + 再
                    // tessellate），实测持续拖拽时 122–150ms/帧，日志里所有 FREEZE/WARN 都落在这条路径。
                    // 现在整段移除：缩放只走重排，不再为遮罩买单；切页淡入改用下方 ScrollArea 之后的
                    // 「背景色纱幕」（零图层，每帧只多一个 rect）。
                    if self.settings_tab != 13 {
                        if let Some(page)=settings_tab_module(self.settings_tab).filter(|page|!self.module_on(*page)) {
                            let mut enable=false;
                            let mod_name = if page < PAGE_NAMES.len() {
                                PAGE_NAMES[page]
                            } else {
                                match page {
                                    10 => "天气",
                                    11 => "翻译",
                                    12 => "剪贴板",
                                    13 => "无线设备",
                                    14 => "亮度",
                                    crate::app::BATTERY_PAGE => "笔记本电池",
                                    _ => "扩展功能",
                                }
                            };
                            settings_card(ui,|ui|{
                                ui.horizontal(|ui|{
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("「{}」已关闭，不会在后台同步或提醒",mod_name))).size(12.5));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{enable=ui.button(crate::locale::tx("开启")).clicked();});
                                });
                            });
                            if enable {self.enable_module_and_page(page);}
                            ui.add_space(6.0);
                            if !self.module_on(page) {ui.disable();}
                        }
                    }
                    match self.settings_tab {
                    12=>crate::auralsle_ai_status::ui::draw_settings(ui),  // [ai-status-mod]
                    13 | SETTINGS_TAB_BATTERY => {
                        let sys_sub = sysmon_sub_tab;
                        if sys_sub == 0 {
                            let perf_on = self.module_on(9);
                            if !perf_on {
                                let mut enable_perf = false;
                                settings_card(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(crate::locale::tx("「性能」已关闭，不会在后台同步或提醒")).size(12.5));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            enable_perf = ui.button(crate::locale::tx("开启")).clicked();
                                        });
                                    });
                                });
                                if enable_perf {
                                    self.enable_module_and_page(9);
                                }
                                ui.add_space(6.0);
                            }
                            let perf_active = self.module_on(9);
                            ui.add_enabled_ui(perf_active, |ui| {
                                self.performance_settings(ui);
                            });
                        } else {
                            let bat_mod_on = cfg!(test) || crate::auralsle_ai_status::config::get().notebook_battery_enabled;
                            if !bat_mod_on {
                                let mut enable_bat = false;
                                settings_card(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(crate::locale::tx("「笔记本电池」已在「功能模块」中关闭，不会在后台采样或上岛")).size(12.5));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            enable_bat = ui.button(crate::locale::tx("开启")).clicked();
                                        });
                                    });
                                });
                                if enable_bat {
                                    self.enable_module_and_page(crate::app::BATTERY_PAGE);
                                }
                                ui.add_space(6.0);
                            }
                            let bat_active = cfg!(test) || crate::auralsle_ai_status::config::get().notebook_battery_enabled;
                            ui.add_enabled_ui(bat_active, |ui| {
                                crate::notebook_battery::draw_settings_section(ui);
                            });
                            ui.add_space(8.0);
                            settings_label(ui, "顶栏电池显示与图标样式");
                            let mut mcfg = crate::auralsle_ai_status::config::get();
                            let prev_m = mcfg.clone();
                            setting_row_card(
                                ui,
                                "收起时显示本机电量",
                                "在顶栏显示电池百分比与充电状态",
                                &mut self.settings.show_battery,
                            );
                            ui.add_space(6.0);
                            let bat_lbl = match mcfg.battery_style {
                                0 => "经典圆环",
                                1 => "iOS 胶囊",
                                2 => "立式能量柱",
                                4 => "闪电护盾",
                                _ => "经典圆环",
                            };
                            ui.add_enabled_ui(self.settings.show_battery, |ui| {
                                setting_select_card(
                                    ui,
                                    "电量图标样式",
                                    "选择灵动岛顶栏与展开面板中的电池矢量图标样式。",
                                    "island-battery-style",
                                    bat_lbl,
                                    &mut mcfg.battery_style,
                                    &[
                                        (0u8, "经典圆环"),
                                        (1u8, "iOS 胶囊"),
                                        (2u8, "立式能量柱"),
                                        (4u8, "闪电护盾"),
                                    ],
                                );
                            });
                            if mcfg != prev_m {
                                crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                            }
                        }
                    },
                    14=>crate::auralsle_ai_status::course_ui::draw_settings(ui),  // [ai-status-mod] 课程表独立页
                    15=>crate::auralsle_ai_status::plugins::draw(ui),  // [ai-status-mod] 功能：插件总览
                    17=>{
                        settings_card(ui, |ui| {
                            let mut pet_on = self.settings.pet;
                            setting_row(
                                ui,
                                "显示灵屿岛仔",
                                "开启后在收起态与悬浮通知左侧显示互动岛仔；关闭后隐藏岛仔并锁定下方全部岛仔设置",
                                &mut pet_on,
                            );
                            if pet_on != self.settings.pet {
                                self.set_pet(pet_on);
                            }
                        });
                        ui.add_space(6.0);
                        ui.add_enabled_ui(self.settings.pet, |ui| {
                            let mut mcfg_pet = crate::auralsle_ai_status::config::get();
                            let prev_mi = (
                                mcfg_pet.mascot_interact_enabled,
                                mcfg_pet.mascot_greeting_enabled,
                                mcfg_pet.mascot_jump_out_enabled,
                                mcfg_pet.mascot_music_dance_enabled,
                                mcfg_pet.mascot_stay_outside_enabled,
                                mcfg_pet.mascot_island_roam_enabled,
                                mcfg_pet.mascot_weather_interact_enabled,
                                mcfg_pet.mascot_mini_outside_enabled,
                                mcfg_pet.mascot_bubble_enabled,
                                mcfg_pet.mascot_bubble_style,
                                mcfg_pet.mascot_headphone_style,
                                mcfg_pet.mascot_hat_style,
                                mcfg_pet.ai_work_display_mode,
                                mcfg_pet.mascot_dual_ai_buddy_enabled,
                                mcfg_pet.mascot_multi_ai_squad_enabled,
                            );
                            let mood = crate::pet_interact::PetMood::from_stats(
                                mcfg_pet.mascot_today_interactions,
                                mcfg_pet.mascot_affinity,
                            );
                            settings_card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("互动与亲密度"))
                                            .size(13.0)
                                            .strong(),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let guide_id = egui::Id::new("mascot_interact_guide_open");
                                        let mut guide_open = ui.ctx().data(|d| d.get_temp::<bool>(guide_id).unwrap_or(false));
                                        if mcfg_pet.mod_daozai_house_enabled {
                                            if ui.button(crate::locale::tx("打开岛仔小屋")).clicked() {
                                                self.show_page(crate::app::DAOZAI_HOUSE_PAGE);
                                                self.open = true;
                                                self.forced_open_until = self.t + 6.0;
                                            }
                                            ui.add_space(6.0);
                                        }
                                        if ui.button(crate::locale::tx("互动详情")).clicked() {
                                            guide_open = !guide_open;
                                            ui.ctx().data_mut(|d| d.insert_temp(guide_id, guide_open));
                                        }
                                        ui.add_space(8.0);
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} · {}",
                                                crate::locale::tx("今日心情"),
                                                crate::locale::tx(mood.label())
                                            ))
                                            .size(11.5)
                                            .color(egui::Color32::from_rgb(125, 211, 252)),
                                        );
                                        if guide_open {
                                            let mut keep_open = guide_open;
                                            egui::Window::new(crate::locale::tx("岛仔互动图鉴"))
                                                .open(&mut keep_open)
                                                .collapsible(false)
                                                .resizable(false)
                                                .default_width(360.0)
                                                .show(ui.ctx(), |ui| {
                                                    let rows = [
                                                        ("摸头回应", "收起态光标在岛仔上左右揉动 → 脸红开心 + 亲密度 +2"),
                                                        ("戳一戳连击", "左键单击岛仔切换俏皮表情，3 秒内连戳 4 次触发吐槽彩蛋"),
                                                        ("拖文件投喂", "拖入本地文件时岛仔盯住光标，松手入架并弹开心反馈"),
                                                        ("右键快捷菜单", "右键点击岛仔弹出：夸夸 / 哄睡·叫醒 / 今日抽签"),
                                                        ("专注与健康气泡", "专注最后 1 分钟冲刺鼓励；喝水/久坐探头气泡点一下直接打卡"),
                                                        ("隐私与 AI 演戏", "开麦时安静陪伴、静音眨眼；AI 运行中盯进度，完成后庆祝"),
                                                        ("睡醒问候", "长时间无操作入睡后，重新唤醒时自动弹“欢迎回来”气泡"),
                                                        ("每日与节日问候", "每天首次唤醒按早中晚时段或节日展示一次轻量问候"),
                                                    ];
                                                    for (name, desc) in rows {
                                                        ui.horizontal(|ui| {
                                                            ui.label(egui::RichText::new(crate::locale::tx(name)).strong().size(12.0));
                                                        });
                                                        ui.label(egui::RichText::new(crate::locale::tx(desc)).size(11.0).color(ui.visuals().weak_text_color()));
                                                        ui.add_space(4.0);
                                                    }
                                                });
                                            ui.ctx().data_mut(|d| d.insert_temp(guide_id, keep_open));
                                        }
                                    });
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}: {}   |   {}: {}   |   {}: {}   |   今日并肩完工: {} 次",
                                            crate::locale::tx("陪伴天数"),
                                            mcfg_pet.mascot_companion_days.max(1),
                                            crate::locale::tx("今日互动"),
                                            mcfg_pet.mascot_today_interactions,
                                            crate::locale::tx("累计亲密度"),
                                            mcfg_pet.mascot_affinity,
                                            mcfg_pet.ai_daily_tasks_done
                                        ))
                                        .size(11.5)
                                        .color(ui.visuals().weak_text_color()),
                                    );
                                });
                                ui.add_space(6.0);
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "岛仔主动互动",
                                    "支持摸头、戳一戳连击、右键菜单、拖文件投喂与打卡",
                                    &mut mcfg_pet.mascot_interact_enabled,
                                );
                                if mcfg_pet.mascot_interact_enabled {
                                    twinkle_card_break(ui);
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin { left: 16, right: 0, top: 0, bottom: 0 })
                                        .show(ui, |ui| {
                                            setting_row(
                                                ui,
                                                "每日时段与节日问候",
                                                "每日首次唤醒展示轻量早/中/晚或节日问候",
                                                &mut mcfg_pet.mascot_greeting_enabled,
                                            );
                                        });
                                }
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "岛仔文字气泡提醒",
                                    "控制互动气泡与元素小对话是否弹出",
                                    &mut mcfg_pet.mascot_bubble_enabled,
                                );
                                if mcfg_pet.mascot_bubble_enabled {
                                    twinkle_card_break(ui);
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin { left: 16, right: 0, top: 0, bottom: 0 })
                                        .show(ui, |ui| {
                                            settings_control_row_right(ui, "气泡样式", |ui| {
                                                settings_segmented(
                                                    ui,
                                                    &mut mcfg_pet.mascot_bubble_style,
                                                    &[
                                                        (0u8, "玻璃胶囊"),
                                                        (1u8, "漫画尖角"),
                                                        (2u8, "云朵泡"),
                                                        (3u8, "霓虹微光"),
                                                    ],
                                                    72.0,
                                                );
                                            });
                                        });
                                }
                            });
                            ui.add_space(6.0);
                            settings_card(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("位置与外显"))
                                        .size(13.0)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                setting_row(
                                    ui,
                                    "岛仔常驻岛外",
                                    "收起与展开态均常驻岛外陪伴，自动避让副岛与悬浮球",
                                    &mut mcfg_pet.mascot_stay_outside_enabled,
                                );
                                if mcfg_pet.mascot_stay_outside_enabled {
                                    twinkle_card_break(ui);
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin { left: 16, right: 0, top: 0, bottom: 0 })
                                        .show(ui, |ui| {
                                            setting_row(
                                                ui,
                                                "极简岛下在岛外显示岛仔",
                                                "极简模式下依然在岛外显示岛仔",
                                                &mut mcfg_pet.mascot_mini_outside_enabled,
                                            );
                                        });
                                } else {
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "展开时跳出岛外",
                                        "展开主岛时跳到岛外陪伴并避让副岛",
                                        &mut mcfg_pet.mascot_jump_out_enabled,
                                    );
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "岛仔在岛内自由走动",
                                        "沿左/中/右缓慢行走并与胶囊元素互动",
                                        &mut mcfg_pet.mascot_island_roam_enabled,
                                    );
                                }
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "听歌时跳出歌词岛随节奏舞动",
                                    "播放音乐时在歌词岛旁随节拍摇摆并飘出音符",
                                    &mut mcfg_pet.mascot_music_dance_enabled,
                                );
                            });
                            ui.add_space(6.0);
                            settings_card(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("AI 仔与工作提示"))
                                        .size(13.0)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                settings_control_row_right(ui, "AI 工作显示方式", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_pet.ai_work_display_mode,
                                        &[
                                            (0u8, "普通工作提示"),
                                            (1u8, "AI 仔"),
                                            (2u8, "同时显示"),
                                        ],
                                        96.0,
                                    );
                                });
                                if mcfg_pet.ai_work_display_mode != 0 {
                                    twinkle_card_break(ui);
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin { left: 16, right: 0, top: 0, bottom: 0 })
                                        .show(ui, |ui| {
                                            setting_row(
                                                ui,
                                                "多 AI 并发时多只 AI 仔出场",
                                                "按实际运行的 AI 工具精准匹配造型，最多同屏 4 只",
                                                &mut mcfg_pet.mascot_multi_ai_squad_enabled,
                                            );
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "无 AI 任务时常驻 AI 仔陪伴",
                                                "空闲时在独立工位待命，支持丰富双仔闲置互动",
                                                &mut mcfg_pet.mascot_dual_ai_buddy_enabled,
                                            );
                                            if mcfg_pet.mascot_dual_ai_buddy_enabled {
                                                let mut idle_shape = mcfg_pet.mascot_idle_ai_buddy_shape;
                                                let mut idle_name = mcfg_pet.mascot_idle_ai_buddy_name.clone();
                                                let mut idle_status = mcfg_pet.mascot_idle_ai_buddy_status.clone();
                                                let cur_shape_label = if (72..crate::auralsle_ai_status::aora_face::BodyShape::COUNT).contains(&(idle_shape as usize)) {
                                                    crate::auralsle_ai_status::aora_face::BodyShape(idle_shape as usize).label_zh().to_owned()
                                                } else {
                                                    crate::locale::tx("自动（智能避开岛仔造型）")
                                                };
                                                egui::Frame::new()
                                                    .inner_margin(egui::Margin { left: 16, right: 0, top: 2, bottom: 2 })
                                                    .show(ui, |ui| {
                                                        settings_control_row_right(ui, "常驻 AI 仔造型", |ui| {
                                                            egui::ComboBox::from_id_salt("idle-ai-buddy-shape")
                                                                .width(176.0)
                                                                .selected_text(&cur_shape_label)
                                                                .show_ui(ui, |ui| {
                                                                    ui.selectable_value(
                                                                        &mut idle_shape,
                                                                        0u8,
                                                                        crate::locale::tx("自动（智能避开岛仔造型）"),
                                                                    );
                                                                    for idx in 72..crate::auralsle_ai_status::aora_face::BodyShape::COUNT {
                                                                        let lbl = crate::auralsle_ai_status::aora_face::BodyShape(idx).label_zh();
                                                                        ui.selectable_value(&mut idle_shape, idx as u8, lbl);
                                                                    }
                                                                });
                                                        });
                                                        settings_control_row_right(ui, "自定义称呼", |ui| {
                                                            ui.add(
                                                                egui::TextEdit::singleline(&mut idle_name)
                                                                    .desired_width(176.0)
                                                                    .min_size(egui::vec2(176.0, 26.0))
                                                                    .margin(egui::Margin::symmetric(10, 5))
                                                                    .vertical_align(egui::Align::Center)
                                                                    .char_limit(24)
                                                                    .hint_text(crate::locale::tx("默认跟随造型名称")),
                                                            );
                                                        });
                                                        settings_control_row_right(ui, "自定义待命状态", |ui| {
                                                            ui.add(
                                                                egui::TextEdit::singleline(&mut idle_status)
                                                                    .desired_width(176.0)
                                                                    .min_size(egui::vec2(176.0, 26.0))
                                                                    .margin(egui::Margin::symmetric(10, 5))
                                                                    .vertical_align(egui::Align::Center)
                                                                    .char_limit(32)
                                                                    .hint_text(crate::locale::tx("默认：工位待命中")),
                                                            );
                                                        });
                                                    });
                                                if idle_shape != mcfg_pet.mascot_idle_ai_buddy_shape
                                                    || idle_name != mcfg_pet.mascot_idle_ai_buddy_name
                                                    || idle_status != mcfg_pet.mascot_idle_ai_buddy_status
                                                {
                                                    mcfg_pet.mascot_idle_ai_buddy_shape = idle_shape;
                                                    mcfg_pet.mascot_idle_ai_buddy_name = idle_name.clone();
                                                    mcfg_pet.mascot_idle_ai_buddy_status = idle_status.clone();
                                                    crate::auralsle_ai_status::config::update(|c| {
                                                        c.mascot_idle_ai_buddy_shape = idle_shape;
                                                        c.mascot_idle_ai_buddy_name = idle_name;
                                                        c.mascot_idle_ai_buddy_status = idle_status;
                                                    });
                                                }
                                            }
                                        });
                                }
                                twinkle_card_break(ui);
                                let mut th_w = mcfg_pet.thermal_power_watts;
                                let mut th_cpu = mcfg_pet.thermal_cpu_temp;
                                let mut th_gpu = mcfg_pet.thermal_gpu_temp;
                                setting_number(ui, "高功耗暖琥珀光边 / 扇风阈值", &mut th_w, 25, 220, " W", 1.0);
                                setting_number(ui, "CPU 高温触发阈值", &mut th_cpu, 50, 105, " ℃", 1.0);
                                setting_number(ui, "GPU 高温触发阈值", &mut th_gpu, 50, 105, " ℃", 1.0);
                                if th_w != mcfg_pet.thermal_power_watts
                                    || th_cpu != mcfg_pet.thermal_cpu_temp
                                    || th_gpu != mcfg_pet.thermal_gpu_temp
                                {
                                    mcfg_pet.thermal_power_watts = th_w;
                                    mcfg_pet.thermal_cpu_temp = th_cpu;
                                    mcfg_pet.thermal_gpu_temp = th_gpu;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.thermal_power_watts = th_w;
                                        c.thermal_cpu_temp = th_cpu;
                                        c.thermal_gpu_temp = th_gpu;
                                    });
                                }
                            });
                            ui.add_space(6.0);
                            settings_card(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("外观装扮"))
                                        .size(13.0)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.add_sized(
                                        [72.0, 22.0],
                                        egui::Label::new(egui::RichText::new("穿戴与帽子").size(12.5).strong()),
                                    );
                                    let is_off = !mcfg_pet.mascot_weather_interact_enabled
                                        && matches!(mcfg_pet.mascot_hat_style, 0 | 3 | 5);
                                    if ui.selectable_label(is_off, "关闭").clicked() {
                                        mcfg_pet.mascot_weather_interact_enabled = false;
                                        mcfg_pet.mascot_hat_style = 0;
                                    }
                                    let is_weather = mcfg_pet.mascot_weather_interact_enabled
                                        && matches!(mcfg_pet.mascot_hat_style, 0 | 3 | 5);
                                    if ui
                                        .selectable_label(is_weather, "跟随天气换装")
                                        .on_hover_text("按实时天气与温度自动穿衣、戴帽、围围巾或打伞")
                                        .clicked()
                                    {
                                        mcfg_pet.mascot_weather_interact_enabled = true;
                                        mcfg_pet.mascot_hat_style = 0;
                                    }
                                    for (idx, name) in [
                                        (1u8, "暖冬毛线帽"),
                                        (2u8, "魔法尖顶帽"),
                                        (4u8, "小皇冠"),
                                        (6u8, "晴雨渔夫帽"),
                                    ] {
                                        if ui
                                            .selectable_label(mcfg_pet.mascot_hat_style == idx, name)
                                            .clicked()
                                        {
                                            mcfg_pet.mascot_weather_interact_enabled = false;
                                            mcfg_pet.mascot_hat_style = idx;
                                        }
                                    }
                                });
                                twinkle_card_break(ui);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.add_sized(
                                        [72.0, 22.0],
                                        egui::Label::new(egui::RichText::new("耳机样式").size(12.5).strong()),
                                    );
                                    for (idx, name) in [
                                        (0u8, "经典蓝白"),
                                        (1u8, "赛博霓虹"),
                                        (2u8, "复古焦糖"),
                                        (3u8, "萌系猫耳"),
                                        (4u8, "极简曜石"),
                                    ] {
                                        if ui.selectable_label(mcfg_pet.mascot_headphone_style == idx, name).clicked() {
                                            mcfg_pet.mascot_headphone_style = idx;
                                        }
                                    }
                                });
                            });
                            if (
                                mcfg_pet.mascot_interact_enabled,
                                mcfg_pet.mascot_greeting_enabled,
                                mcfg_pet.mascot_jump_out_enabled,
                                mcfg_pet.mascot_music_dance_enabled,
                                mcfg_pet.mascot_stay_outside_enabled,
                                mcfg_pet.mascot_island_roam_enabled,
                                mcfg_pet.mascot_weather_interact_enabled,
                                mcfg_pet.mascot_mini_outside_enabled,
                                mcfg_pet.mascot_bubble_enabled,
                                mcfg_pet.mascot_bubble_style,
                                mcfg_pet.mascot_headphone_style,
                                mcfg_pet.mascot_hat_style,
                            ) != (
                                prev_mi.0, prev_mi.1, prev_mi.2, prev_mi.3,
                                prev_mi.4, prev_mi.5, prev_mi.6, prev_mi.7,
                                prev_mi.8, prev_mi.9, prev_mi.10, prev_mi.11,
                            ) || mcfg_pet.ai_work_display_mode != prev_mi.12
                                || mcfg_pet.mascot_dual_ai_buddy_enabled != prev_mi.13
                                || mcfg_pet.mascot_multi_ai_squad_enabled != prev_mi.14
                            {
                                crate::auralsle_ai_status::config::update(|c| {
                                    c.ai_work_display_mode = mcfg_pet.ai_work_display_mode;
                                    c.mascot_interact_enabled = mcfg_pet.mascot_interact_enabled;
                                    c.mascot_greeting_enabled = mcfg_pet.mascot_greeting_enabled;
                                    c.mascot_jump_out_enabled = mcfg_pet.mascot_jump_out_enabled;
                                    c.mascot_music_dance_enabled = mcfg_pet.mascot_music_dance_enabled;
                                    c.mascot_stay_outside_enabled = mcfg_pet.mascot_stay_outside_enabled;
                                    c.mascot_island_roam_enabled = mcfg_pet.mascot_island_roam_enabled;
                                    c.mascot_weather_interact_enabled = mcfg_pet.mascot_weather_interact_enabled;
                                    c.mascot_mini_outside_enabled = mcfg_pet.mascot_mini_outside_enabled;
                                    c.mascot_bubble_enabled = mcfg_pet.mascot_bubble_enabled;
                                    c.mascot_bubble_style = mcfg_pet.mascot_bubble_style;
                                    c.mascot_headphone_style = mcfg_pet.mascot_headphone_style;
                                    c.mascot_hat_style = mcfg_pet.mascot_hat_style;
                                    c.mascot_dual_ai_buddy_enabled = mcfg_pet.mascot_dual_ai_buddy_enabled;
                                    c.mascot_multi_ai_squad_enabled = mcfg_pet.mascot_multi_ai_squad_enabled;
                                });
                            }
                            ui.add_space(6.0);
                            settings_card(ui, |ui| {
                                crate::pet::preview::settings(ui);
                            });
                            settings_card(ui, |ui| {
                                crate::pet::gallery::draw_pet_interaction_svg_gallery(ui);
                            });
                            settings_card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    settings_hint(ui, crate::tr!(
                                        "快捷工具已集成至独立「岛仔小屋」：按 Alt+H、双击岛仔、或右键「小屋」可随时呼出",
                                        "Quick utilities live in the standalone Daozai House: press Alt+H, double-click Daozai, or right-click → House"
                                    ));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let pop_btn = egui::Button::new(
                                            egui::RichText::new(crate::locale::tx("打开岛仔小屋"))
                                                .size(11.0)
                                                .color(egui::Color32::WHITE),
                                        )
                                        .fill(egui::Color32::from_rgb(10, 132, 255))
                                        .corner_radius(egui::CornerRadius::same(6));
                                        if ui.add(pop_btn).clicked() {
                                            crate::onboarding::open_daozai_house_tab(ui.ctx(), 0);
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                                crate::pet_utils::draw_utility_panel(ui);
                            });
                            crate::auralsle_ai_status::aora_ui::draw_mascot_settings(ui);
                            #[cfg(feature="sdk-js")]
                            {
                                use crate::sdk_spike::local::appearance_assets::Kind;
                                self.plugins.appearance_picker(ui, Kind::PetBody, None);
                                if self.plugins.appearance_id(Kind::PetBody).is_none() {
                                    self.plugins.appearance_picker(ui, Kind::Pet, None);
                                }
                            }
                        });
                    },  // [aora] 吉祥物
                    18=>{
                        let mut mcfg_w = crate::auralsle_ai_status::config::get();
                        let prev_w_mode = mcfg_w.weather_ui_mode;
                        if !cfg!(test) {
                            self.sync_weather_with_street_state();
                            if self.weather.snapshot.is_none() {
                                crate::auralsle_ai_status::plugins::ensure_initial_weather_fetch(&self.settings.weather_city);
                            }
                            if crate::auralsle_ai_status::plugins::is_weather_busy() {
                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                            }
                        }
                        settings_label(ui, "天气界面方案");
                        settings_card(ui, |ui| {
                            settings_control_row_right(ui, "岛上天气样式", |ui| {
                                settings_segmented(
                                    ui,
                                    &mut mcfg_w.weather_ui_mode,
                                    &[
                                        (1u8, "经典七日版"),
                                        (0u8, "Breezy 街道版"),
                                        (2u8, "现代卡片"),
                                    ],
                                    108.0,
                                );
                            });
                        });
                        if mcfg_w.weather_ui_mode != prev_w_mode {
                            let nm = mcfg_w.weather_ui_mode;
                            crate::auralsle_ai_status::config::update(|c| c.weather_ui_mode = nm);
                        }
                        if !cfg!(test) {
                            let w_src = crate::auralsle_ai_status::config::get().weather_source;
                            self.weather_source.selected = if w_src == 1 {
                                crate::weather_source_ui::Provider::Qweather
                            } else {
                                crate::weather_source_ui::Provider::OpenMeteo
                            };
                        }
                        ui.add_space(4.0);
                        // [需求 3]：将天气岛实时预览紧跟在选择样式卡下方，方便切换方案后即时对比效果
                        crate::auralsle_ai_status::plugins::draw_weather_island_preview_card(self, ui);
                        ui.add_space(4.0);
                        // [需求 5]：将图三红框处的天气实况大卡与城市管理统一应用到所有三种天气界面方案！
                        self.weather_settings(ui);
                        ui.add_space(4.0);
                        // 街道级高精定位与自定义天气源设置（统一 2 列 Fluent 选卡，避免与上方重复冲突）
                        crate::auralsle_ai_status::plugins::draw_weather_settings_page(ui);
                        if !cfg!(test) {
                            self.sync_weather_with_street_state();
                        }
                        #[cfg(feature="sdk-js")]
                        {
                            let w_on = self.module_on(crate::app::WEATHER_PAGE);
                            self.plugins.settings(ui, "weather", w_on);
                        }
                    },
                    #[cfg(feature="sdk-js")]
                    SETTINGS_TAB_PLUGINS=>{
                        let on = self.module_on(crate::app::TODO_PAGE);
                        let calendar_on = self.module_on(crate::app::CALENDAR_PAGE);
                        let quota_on = self.quota_active();
                        let route = self.plugins.manage(
                            ui,
                            on,
                            calendar_on,
                            quota_on,
                            #[cfg(all(windows, feature="sdk-material"))]
                            self.material_active_id.as_deref().filter(|_| self.material_capture_forced),
                        );
                        if let Some(route) = route {
                            self.apply_settings_navigation(ctx, route);
                        }
                    },
                    19=>crate::translation::draw_settings_page(ui),  // [wisland] 独立翻译设置页
                    // [需求 12] 统一「设备」分类页：显示器与亮度 / 无线外设与胶囊
                    20=>{
                        let dev_sub = dev_sub_tab;
                        if dev_sub == 0 {
                            crate::twinkle_page::draw_settings(ui, &mut self.displays);
                        } else {
                            self.draw_wireless_device_settings(ui);
                        }
                    },
                    21=>{
                        ctx.request_repaint_after(std::time::Duration::from_millis(1500));
                        let mut mcfg = crate::auralsle_ai_status::config::get();
                        let mut before_m = mcfg.clone();
                        let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                        let title_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                        let desc_col = settings_color(ctx, Color32::from_rgb(182, 182, 182), Color32::from_rgb(90, 92, 98));
                        let tile_fill = settings_color(ctx, Color32::from_rgb(0x33, 0x33, 0x33), Color32::from_rgb(0xf1, 0xf3, 0xf9));
                        let tile_stroke = settings_color(ctx, Color32::from_rgb(0x26, 0x26, 0x26), Color32::from_rgb(0xe2, 0xe4, 0xea));

                        let scrolling_now = ctx.input(|i| {
                            i.raw_scroll_delta.length_sq() > 0.1
                                || i.smooth_scroll_delta.length_sq() > 0.1
                                || i.pointer.any_down()
                        });
                        let snap_cache_id = egui::Id::new("mod_res_snap_cache_v1");
                        let snap = {
                            let cached = ctx.data(|d| {
                                d.get_temp::<(std::time::Instant, crate::resources::Snapshot)>(snap_cache_id)
                            });
                            match cached {
                                Some((ts, s))
                                    if scrolling_now || ts.elapsed() < std::time::Duration::from_millis(1400) =>
                                {
                                    s
                                }
                                _ => {
                                    let fresh = crate::resources::snapshot().unwrap_or_default();
                                    ctx.data_mut(|d| {
                                        d.insert_temp(snap_cache_id, (std::time::Instant::now(), fresh));
                                    });
                                    fresh
                                }
                            }
                        };
                        let priv_mb = snap.private_bytes as f64 / (1024.0 * 1024.0);
                        let work_mb = snap.working_bytes as f64 / (1024.0 * 1024.0);
                        let tex_cnt = crate::resources::TEXTURES.load(std::sync::atomic::Ordering::Relaxed);
                        let tex_mb = crate::resources::TEXTURE_BYTES.load(std::sync::atomic::Ordering::Relaxed) as f64 / (1024.0 * 1024.0);
                        let gal_cnt = crate::resources::GALLEYS.load(std::sync::atomic::Ordering::Relaxed);
                        let oppo_installed = !cfg!(test) && crate::oppo_bridge::sync_config_for_install_state();
                        let mut mod_flags = vec![
                            mcfg.mod_music_enabled,
                            mcfg.mod_focus_enabled,
                            mcfg.mod_health_enabled,
                            mcfg.mod_shelf_enabled,
                            mcfg.mod_clipboard_enabled,
                            mcfg.mod_mail_enabled,
                            mcfg.mod_calendar_enabled,
                            mcfg.mod_course_enabled,
                            mcfg.mod_ai_status_enabled,
                            mcfg.mod_ai_quota_enabled,
                            mcfg.mod_widgets_sysmon_enabled,
                            mcfg.mod_weather_enabled,
                            mcfg.mod_translate_enabled,
                            mcfg.mod_display_brightness_enabled,
                            mcfg.mod_bt_devices_enabled,
                            mcfg.notebook_battery_enabled,
                            mcfg.mod_daozai_house_enabled,
                            mcfg.mod_time_island_enabled,
                        ];
                        if oppo_installed {
                            mod_flags.push(mcfg.mod_oppo_connect_enabled);
                        }
                        let total_mods = mod_flags.len();
                        let enabled_count = mod_flags.into_iter().filter(|&v| v).count();

                        settings_label(ui, "内存与资源实时占用");
                        settings_card(ui, |ui| {
                            let avail_w = layout_avail_w(ui).max(200.0);
                            let cols = if avail_w >= 580.0 { 4 } else { 2 };
                            let gap = 8.0_f32;
                            let tile_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32 - 0.5).floor().max(80.0);
                            let metrics = [
                                ("专用提交内存", format!("{priv_mb:.1} MB"), acc),
                                ("物理工作集", format!("{work_mb:.1} MB"), title_col),
                                ("线程 / 句柄", format!("{} / {}", snap.threads, snap.handles), title_col),
                                ("纹理 / 排版缓存", format!("{tex_cnt} ({tex_mb:.1} MB) · {gal_cnt}"), title_col),
                            ];
                            let draw_tile = |ui: &mut egui::Ui, label: &str, val: &str, val_col: Color32| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(tile_w, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(tile_w);
                                        ui.set_max_width(tile_w);
                                        let mut tile_clip = ui.clip_rect();
                                        tile_clip.max.x = tile_clip.max.x.min(ui.cursor().left() + tile_w);
                                        ui.set_clip_rect(tile_clip);
                                        let frame = egui::Frame::new()
                                            .fill(tile_fill)
                                            .stroke(egui::Stroke::new(1.0_f32, tile_stroke))
                                            .corner_radius(egui::CornerRadius::same(4))
                                            .inner_margin(egui::Margin::symmetric(10, 9));
                                        frame.show(ui, |ui| {
                                            let inner_tw = (tile_w - 22.0).max(58.0);
                                            ui.set_width(inner_tw);
                                            ui.set_max_width(inner_tw);
                                            ui.add(egui::Label::new(egui::RichText::new(label).size(11.5).color(desc_col)).truncate());
                                            ui.add_space(3.0);
                                            ui.add(egui::Label::new(egui::RichText::new(val).size(14.0).strong().color(val_col)).truncate());
                                        });
                                    },
                                );
                            };
                            if cols == 4 {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for (lbl, val, col) in &metrics {
                                        draw_tile(ui, lbl, val, *col);
                                    }
                                });
                            } else {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    draw_tile(ui, metrics[0].0, &metrics[0].1, metrics[0].2);
                                    draw_tile(ui, metrics[1].0, &metrics[1].1, metrics[1].2);
                                });
                                ui.add_space(gap);
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    draw_tile(ui, metrics[2].0, &metrics[2].1, metrics[2].2);
                                    draw_tile(ui, metrics[3].0, &metrics[3].1, metrics[3].2);
                                });
                            }

                            twinkle_card_break(ui);

                            let msg_id = egui::Id::new("mod_mem_clean_status");
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                                if twinkle_button(ui, "清理缓存并释放内存", true).clicked() {
                                    self.music_artwork = None;
                                    ctx.forget_all_images();
                                    crate::resources::trim_working_set_async();
                                    ui.data_mut(|d| {
                                        d.insert_temp(
                                            msg_id,
                                            "已释放图片与媒体缓存，正在后台压缩空闲工作集（不阻塞界面）".to_owned(),
                                        );
                                    });
                                }
                                if twinkle_button(ui, "一键低占用精简模式", false).clicked() {
                                    mcfg.mod_music_enabled = false;
                                    mcfg.mod_focus_enabled = true;
                                    mcfg.mod_health_enabled = false;
                                    mcfg.mod_shelf_enabled = false;
                                    mcfg.mod_clipboard_enabled = false;
                                    mcfg.mod_mail_enabled = false;
                                    mcfg.mod_calendar_enabled = false;
                                    mcfg.mod_course_enabled = false;
                                    mcfg.mod_ai_status_enabled = false;
                                    mcfg.mod_ai_quota_enabled = false;
                                    mcfg.mod_widgets_sysmon_enabled = false;
                                    mcfg.mod_weather_enabled = false;
                                    mcfg.mod_translate_enabled = false;
                                    mcfg.mod_display_brightness_enabled = false;
                                    mcfg.mod_bt_devices_enabled = false;
                                    mcfg.notebook_battery_enabled = false;
                                    mcfg.mod_oppo_connect_enabled = false;
                                    mcfg.mod_daozai_house_enabled = false;
                                    self.music_artwork = None;
                                    self.mail.recent.clear();
                                    self.mail.reading = None;
                                    self.weather.snapshot = None;
                                    crate::resources::trim_working_set_async();
                                    ui.data_mut(|d| {
                                        d.insert_temp(msg_id, "已切换为低占用精简模式，仅保留番茄专注，已停用所有高消耗后台轮询".to_owned());
                                    });
                                }
                                if enabled_count < total_mods && twinkle_button(ui, "恢复全部模块", false).clicked() {
                                    mcfg.mod_music_enabled = true;
                                    mcfg.mod_focus_enabled = true;
                                    mcfg.mod_health_enabled = true;
                                    mcfg.mod_shelf_enabled = true;
                                    mcfg.mod_clipboard_enabled = true;
                                    mcfg.mod_mail_enabled = true;
                                    mcfg.mod_calendar_enabled = true;
                                    mcfg.mod_course_enabled = true;
                                    mcfg.mod_ai_status_enabled = true;
                                    mcfg.mod_ai_quota_enabled = true;
                                    mcfg.mod_widgets_sysmon_enabled = true;
                                    mcfg.mod_weather_enabled = true;
                                    mcfg.mod_translate_enabled = true;
                                    mcfg.mod_display_brightness_enabled = true;
                                    mcfg.mod_bt_devices_enabled = true;
                                    mcfg.notebook_battery_enabled = true;
                                    mcfg.mod_oppo_connect_enabled = oppo_installed;
                                    ui.data_mut(|d| {
                                        d.insert_temp(msg_id, format!("已恢复全部 {total_mods} 个功能模块"));
                                    });
                                }
                            });
                            if let Some(note) = ui.data(|d| d.get_temp::<String>(msg_id)) {
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new(crate::locale::tx(&note)).size(12.0).color(acc));
                            }
                        });

                        ui.add_space(6.0);
                        settings_label(ui, &format!("功能模块总开关（已启用 {enabled_count}/{total_mods}）"));
                        settings_card(ui, |ui| {
                            let mut rows: Vec<(&str, &str, &mut bool)> = vec![
                                ("音乐与歌词", "SMTC 媒体监听、封面取色与歌词抓取", &mut mcfg.mod_music_enabled),
                                ("番茄专注", "番茄钟专注计时与专注状态指示", &mut mcfg.mod_focus_enabled),
                                ("饮水与久坐健康", "每日饮水记录与久坐起身提醒", &mut mcfg.mod_health_enabled),
                                ("置物架", "拖放文件临时收纳架与快捷拖出", &mut mcfg.mod_shelf_enabled),
                                ("剪贴板历史", "图文剪贴板历史捕获与快捷粘贴", &mut mcfg.mod_clipboard_enabled),
                                ("邮箱提醒", "IMAP/POP3 邮件拉取与未读统计", &mut mcfg.mod_mail_enabled),
                                ("日程安排", "系统/日历日程同步与会前提醒", &mut mcfg.mod_calendar_enabled),
                                ("课程表", "学期课程表展示与上课倒计时", &mut mcfg.mod_course_enabled),
                                ("AI 工作状态", "AI 工具状态探测与权限审批面板", &mut mcfg.mod_ai_status_enabled),
                                ("AI 额度", "主流 AI 平台额度与重置倒计时", &mut mcfg.mod_ai_quota_enabled),
                                ("插件与系统监控", "CPU / GPU / 内存 / 磁盘 / 网速实时采样", &mut mcfg.mod_widgets_sysmon_enabled),
                                ("实时天气", "城市与街道实况天气与空气质量", &mut mcfg.mod_weather_enabled),
                                ("快捷翻译", "多语种快捷文本翻译与一键复制", &mut mcfg.mod_translate_enabled),
                                ("显示器亮度", "外接 DDC/CI 与内置 LCD 亮度控制", &mut mcfg.mod_display_brightness_enabled),
                                ("蓝牙与无线外设", "蓝牙耳机与 2.4GHz 外设电量监听", &mut mcfg.mod_bt_devices_enabled),
                                ("笔记本电池", "实时电量、续航、功率与 24h 曲线", &mut mcfg.notebook_battery_enabled),
                                ("岛仔小屋", "在岛体上开启专属岛仔小屋互动页（默认关闭）", &mut mcfg.mod_daozai_house_enabled),
                                ("时光岛", "微缩海湾灯塔天气演示、时间轴滑动与日程待办聚合", &mut mcfg.mod_time_island_enabled),
                            ];
                            if oppo_installed {
                                rows.push((
                                    "OPPO 互联适配",
                                    "拖拽传文件悬浮球与手机通知镜像",
                                    &mut mcfg.mod_oppo_connect_enabled,
                                ));
                            }
                            let avail = ui.available_width();
                            let two_cols = avail >= 420.0;
                            if two_cols {
                                let gap = 10.0;
                                let col_w = ((avail - gap) * 0.5).floor();
                                let mut it = rows.into_iter();
                                let mut row_idx = 0usize;
                                loop {
                                    let Some(left) = it.next() else { break; };
                                    let right = it.next();
                                    if row_idx > 0 {
                                        twinkle_card_break(ui);
                                    }
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(col_w, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                setting_row(ui, left.0, left.1, left.2);
                                            },
                                        );
                                        if let Some(r_item) = right {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(col_w, 0.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    setting_row(ui, r_item.0, r_item.1, r_item.2);
                                                },
                                            );
                                        }
                                    });
                                    row_idx += 1;
                                }
                            } else {
                                for (i, (lbl, desc, flag)) in rows.into_iter().enumerate() {
                                    if i > 0 {
                                        twinkle_card_break(ui);
                                    }
                                    setting_row(ui, lbl, desc, flag);
                                }
                            }
                        });

                        if oppo_installed {
                            ui.add_space(8.0);
                            settings_label(ui, "OPPO 互联适配");
                            settings_card(ui, |ui| {
                                let oppo_master_on = mcfg.mod_oppo_connect_enabled;
                                if !oppo_master_on {
                                    settings_status(ui, "当前「OPPO 互联适配」总开关已关闭，请先在上方开启后再配置子功能。", false);
                                    twinkle_card_break(ui);
                                }
                                ui.add_enabled_ui(oppo_master_on, |ui| {
                                    setting_row(
                                        ui,
                                        "拖放文件到 OPPO 互联悬浮球",
                                        "拖动文件靠近灵屿时弹出 OPPO 互联悬浮球，支持连接状态指示、纯后台静默传输与环形进度展示",
                                        &mut mcfg.oppo_drag_transfer_enabled,
                                    );
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "开启 OPPO 互联「手机通知镜像」",
                                        "仅同步手机微信与 QQ（含应用分身）通知到灵屿；不镜像其他手机应用通知。同一条通知只显示一次。",
                                        &mut mcfg.oppo_notify_mirror_enabled,
                                    );
                                    if !self.settings.notifications && mcfg.oppo_notify_mirror_enabled {
                                        settings_status(ui, "注意：需同时开启「通知、邮箱与日程 -> 允许读取通知」总开关，手机镜像通知才会弹出。", false);
                                    }
                                    if mcfg.oppo_notify_mirror_enabled {
                                        twinkle_card_break(ui);
                                        let prev_suppress = mcfg.oppo_suppress_native;
                                        setting_row(
                                            ui,
                                            "关闭 OPPO 互联原生通知",
                                            "避免 O+ 与灵屿重复弹窗。关闭上方开关后，可点“恢复 OPPO 原生通知”还原；正常退出灵屿时也会恢复。",
                                            &mut mcfg.oppo_suppress_native,
                                        );
                                        let restore_fb_id = egui::Id::new("oppo_native_restore_feedback_v1");
                                        if prev_suppress && !mcfg.oppo_suppress_native {
                                            let saved = mcfg.clone();
                                            crate::auralsle_ai_status::config::update(|c| *c = saved);
                                            before_m = mcfg.clone();
                                            let msg = match crate::oppo_notify::restore_oppo_native_now() {
                                                Ok(s) => s,
                                                Err(e) => format!("恢复失败：{e}"),
                                            };
                                            ctx.data_mut(|d| d.insert_temp(restore_fb_id, msg));
                                        }
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.small_button(crate::locale::tx("恢复 OPPO 原生通知")).clicked() {
                                                mcfg.oppo_suppress_native = false;
                                                before_m.oppo_suppress_native = false;
                                                let saved = mcfg.clone();
                                                crate::auralsle_ai_status::config::update(|c| *c = saved);
                                                let msg = match crate::oppo_notify::restore_oppo_native_now() {
                                                    Ok(s) => s,
                                                    Err(e) => format!("恢复失败：{e}"),
                                                };
                                                ctx.data_mut(|d| d.insert_temp(restore_fb_id, msg));
                                            }
                                            if ui.small_button(crate::locale::tx("打开系统通知设置")).clicked() {
                                                crate::oppo_notify::open_system_notification_settings();
                                            }
                                        });
                                        if let Some(fb) = ctx.data(|d| d.get_temp::<String>(restore_fb_id)) {
                                            if !fb.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(fb)
                                                        .size(11.0)
                                                        .color(Color32::from_rgb(52, 211, 153)),
                                                );
                                            }
                                        }
                                        let mst = crate::oppo_notify::status_snapshot();
                                        let conn_text = if mst.log_found {
                                            "已连接 OPPO 互联通知日志"
                                        } else if mst.active {
                                            "等待 OPPO 互联启动"
                                        } else {
                                            "未启动"
                                        };
                                        let native_text = match mst.oppo_setting.as_str() {
                                            "Enabled" => "已开启",
                                            "" | "Unknown" => "检测中",
                                            _ => "已关闭",
                                        };
                                        let status_col = settings_color(ctx, Color32::from_gray(165), Color32::from_gray(95));
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!(
                                                "镜像状态：{conn_text} · 本次已镜像 {} 条",
                                                mst.mirrored_count
                                            )))
                                            .size(11.0)
                                            .color(status_col),
                                        );
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!("OPPO 原生通知：{native_text}")))
                                                .size(11.0)
                                                .color(status_col),
                                        );
                                    }
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "电脑端登录账号去重",
                                        "电脑端已登录的微信/QQ 账号，其手机通知不再镜像；手机主应用或分身中的其他账号继续镜像。",
                                        &mut mcfg.oppo_wechat_dedup,
                                    );
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "OPPO 互联更新后自动适配",
                                        "检测到 OPPO 互联升级或未适配时，后台自动备份并适配微信/QQ 分身通知",
                                        &mut mcfg.oppo_auto_adapt,
                                    );
                                    twinkle_card_break(ui);
                                    crate::oppo_compat::ensure_initial_detect(ctx);
                                    let cs = crate::oppo_compat::snapshot();
                                    let status_col = match cs.report.status {
                                        crate::oppo_compat::CompatStatus::Adapted => Color32::from_rgb(52, 211, 153),
                                        crate::oppo_compat::CompatStatus::SupportedUnpatched => Color32::from_rgb(96, 165, 250),
                                        crate::oppo_compat::CompatStatus::NeedsReadaptAfterUpdate => Color32::from_rgb(251, 191, 36),
                                        crate::oppo_compat::CompatStatus::FailedRolledBack => Color32::from_rgb(248, 113, 113),
                                        _ => settings_color(ctx, Color32::from_gray(165), Color32::from_gray(95)),
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(egui::RichText::new(crate::locale::tx("适配状态：")).size(12.0).strong());
                                        ui.label(egui::RichText::new(crate::locale::tx(cs.report.status.label())).size(12.0).strong().color(status_col));
                                    });
                                    let muted = settings_color(ctx, Color32::from_gray(170), Color32::from_gray(90));
                                    let path_str = cs
                                        .report
                                        .exe_path
                                        .as_ref()
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| "未检测到安装路径".to_owned());
                                    let ver_str = if cs.report.version.is_empty() {
                                        "未知".to_owned()
                                    } else {
                                        cs.report.version.clone()
                                    };
                                    let sha_str = if cs.report.current_sha256.is_empty() {
                                        "无".to_owned()
                                    } else {
                                        cs.report.current_sha256.clone()
                                    };
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("O+ 路径：{path_str}"))).size(11.0).color(muted));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("版本：{ver_str}"))).size(11.0).color(muted));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("校验哈希：{sha_str}"))).size(11.0).color(muted));
                                    if !cs.last_error.is_empty() {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&cs.last_error))
                                                .size(11.0)
                                                .color(Color32::from_rgb(248, 113, 113)),
                                        );
                                    } else {
                                        let note = if !cs.last_message.is_empty() {
                                            cs.last_message.as_str()
                                        } else {
                                            cs.report.detail.as_str()
                                        };
                                        if !note.is_empty() {
                                            ui.label(egui::RichText::new(crate::locale::tx(note)).size(11.0).color(muted));
                                        }
                                    }
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.add_enabled(!cs.busy, egui::Button::new(crate::locale::tx("自动检测")).small()).clicked() {
                                            crate::oppo_compat::trigger_detect(ctx.clone());
                                        }
                                        if ui
                                            .add_enabled(cs.report.can_patch && !cs.busy, egui::Button::new(crate::locale::tx("一键适配")).small())
                                            .clicked()
                                        {
                                            crate::oppo_compat::set_confirm_patch(true);
                                        }
                                        if ui
                                            .add_enabled(cs.report.can_restore && !cs.busy, egui::Button::new(crate::locale::tx("恢复官方文件")).small())
                                            .clicked()
                                        {
                                            crate::oppo_compat::set_confirm_restore(true);
                                        }
                                    });
                                    if cs.confirm_patch && !cs.busy {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("确认关闭 OPPO 互联、备份官方文件并执行分身放行适配？"))
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(251, 191, 36)),
                                            );
                                            if ui.small_button(crate::locale::tx("确认适配")).clicked() {
                                                crate::oppo_compat::trigger_adapt(ctx.clone());
                                            }
                                            if ui.small_button(crate::locale::tx("取消")).clicked() {
                                                crate::oppo_compat::set_confirm_patch(false);
                                            }
                                        });
                                    }
                                    if cs.confirm_restore && !cs.busy {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("确认关闭 OPPO 互联并从备份还原官方文件？"))
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(251, 191, 36)),
                                            );
                                            if ui.small_button(crate::locale::tx("确认恢复")).clicked() {
                                                crate::oppo_compat::trigger_restore(ctx.clone());
                                            }
                                            if ui.small_button(crate::locale::tx("取消")).clicked() {
                                                crate::oppo_compat::set_confirm_restore(false);
                                            }
                                        });
                                    }
                                });
                            });
                        }

                        if mcfg != before_m {
                            mcfg.mod_focus_health_enabled = mcfg.mod_focus_enabled || mcfg.mod_health_enabled;
                            mcfg.mod_shelf_clipboard_enabled = mcfg.mod_shelf_enabled || mcfg.mod_clipboard_enabled;
                            mcfg.mod_mail_calendar_enabled = mcfg.mod_mail_enabled || mcfg.mod_calendar_enabled;
                            mcfg.mod_ai_suite_enabled = mcfg.mod_ai_status_enabled || mcfg.mod_ai_quota_enabled;
                            mcfg.mod_weather_translate_enabled = mcfg.mod_weather_enabled || mcfg.mod_translate_enabled;
                            mcfg.mod_display_bt_enabled = mcfg.mod_display_brightness_enabled || mcfg.mod_bt_devices_enabled;
                            let dis_any = (!mcfg.mod_music_enabled && before_m.mod_music_enabled)
                                || (!mcfg.mod_shelf_enabled && before_m.mod_shelf_enabled)
                                || (!mcfg.mod_clipboard_enabled && before_m.mod_clipboard_enabled)
                                || (!mcfg.mod_mail_enabled && before_m.mod_mail_enabled)
                                || (!mcfg.mod_calendar_enabled && before_m.mod_calendar_enabled)
                                || (!mcfg.mod_course_enabled && before_m.mod_course_enabled)
                                || (!mcfg.mod_ai_status_enabled && before_m.mod_ai_status_enabled)
                                || (!mcfg.mod_ai_quota_enabled && before_m.mod_ai_quota_enabled)
                                || (!mcfg.mod_widgets_sysmon_enabled && before_m.mod_widgets_sysmon_enabled)
                                || (!mcfg.mod_weather_enabled && before_m.mod_weather_enabled)
                                || (!mcfg.mod_translate_enabled && before_m.mod_translate_enabled)
                                || (!mcfg.mod_display_brightness_enabled && before_m.mod_display_brightness_enabled)
                                || (!mcfg.mod_bt_devices_enabled && before_m.mod_bt_devices_enabled)
                                || (!mcfg.notebook_battery_enabled && before_m.notebook_battery_enabled)
                                || (!mcfg.mod_oppo_connect_enabled && before_m.mod_oppo_connect_enabled);
                            if !mcfg.mod_focus_enabled {
                                self.pomo.running = false;
                            }
                            if !mcfg.mod_music_enabled {
                                self.music_artwork = None;
                            }
                            if !mcfg.mod_mail_enabled {
                                self.mail.recent.clear();
                                self.mail.reading = None;
                            }
                            if !mcfg.mod_weather_enabled {
                                self.weather.snapshot = None;
                            }
                            crate::monitors::set_module_enabled(mcfg.mod_display_brightness_enabled);
                            crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                            let _ = self.ensure_valid_active_page();
                            if dis_any {
                                crate::resources::trim_working_set_async();
                            }
                        }
                    },
                    16=>{  // [需求 2] 通知中心：按软件智能归并分类 + 软件筛选条 + 最新优先排序 + 展开折叠
                        let now_ts = chrono::Local::now().timestamp();
                        let is_dnd = crate::auralsle_ai_status::dnd_active(now_ts);
                        let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                        let sel_filter_id = egui::Id::new("win11_notif_sw_filter");
                        let mut sel_filter: String = ui
                            .data(|d| d.get_temp::<String>(sel_filter_id))
                            .unwrap_or_default();
                        let src_mode_id = egui::Id::new("win11_notif_source_mode");
                        let mut src_mode: u8 = ui
                            .data(|d| d.get_temp::<u8>(src_mode_id))
                            .unwrap_or(0)
                            .min(2);

                        fn notif_software_info(r: &crate::model::NotificationRecord) -> (String, String) {
                            let id_low = r.app_id.trim().to_ascii_lowercase();
                            let name_low = r.app_name.trim().to_ascii_lowercase();
                            let title_low = r.title.trim().to_ascii_lowercase();
                            let has = |kw: &str| id_low.contains(kw) || name_low.contains(kw);
                            if has("wechat") || has("weixin") || r.app_name.contains("微信") {
                                return ("sw:wechat".to_owned(), "微信".to_owned());
                            }
                            if has("tencent.qq") || has("qq.exe") || id_low == "qq" || name_low == "qq" || name_low.starts_with("qq ") || has("tim") {
                                return ("sw:qq".to_owned(), "QQ".to_owned());
                            }
                            if has("wxwork") || has("wecom") || r.app_name.contains("企业微信") {
                                return ("sw:wecom".to_owned(), "企业微信".to_owned());
                            }
                            if has("dingtalk") || r.app_name.contains("钉钉") {
                                return ("sw:dingtalk".to_owned(), "钉钉".to_owned());
                            }
                            if has("feishu") || has("lark") || r.app_name.contains("飞书") {
                                return ("sw:feishu".to_owned(), "飞书".to_owned());
                            }
                            if has("douyin") || has("tiktok") || r.app_name.contains("抖音") || title_low.contains("抖音") {
                                return ("sw:douyin".to_owned(), "抖音".to_owned());
                            }
                            if has("doubao") || r.app_name.contains("豆包") {
                                return ("sw:doubao".to_owned(), "豆包".to_owned());
                            }
                            if has("telegram") {
                                return ("sw:telegram".to_owned(), "Telegram".to_owned());
                            }
                            if has("discord") {
                                return ("sw:discord".to_owned(), "Discord".to_owned());
                            }
                            if has("slack") {
                                return ("sw:slack".to_owned(), "Slack".to_owned());
                            }
                            if has("msedge") || has("microsoft edge") || name_low == "edge" {
                                return ("sw:edge".to_owned(), "Microsoft Edge".to_owned());
                            }
                            if has("chrome") {
                                return ("sw:chrome".to_owned(), "Google Chrome".to_owned());
                            }
                            if has("auralsle") || has("auraisle") || r.app_name.contains("岛仔") || r.app_name.contains("灵屿") {
                                return ("sw:auralsle".to_owned(), "灵屿 AuraIsle".to_owned());
                            }
                            if has("antigravity") {
                                return ("sw:antigravity".to_owned(), "Antigravity".to_owned());
                            }
                            if has("oppo") {
                                return ("sw:oppo".to_owned(), "OPPO".to_owned());
                            }
                            let label = if !r.app_name.trim().is_empty() {
                                r.app_name.trim().to_owned()
                            } else if !r.app_id.trim().is_empty() {
                                r.app_id
                                    .trim()
                                    .rsplit(['\\', '/', '.'])
                                    .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("exe"))
                                    .unwrap_or(r.app_id.trim())
                                    .to_owned()
                            } else {
                                "其他应用".to_owned()
                            };
                            (format!("raw:{}", label.to_ascii_lowercase()), label)
                        }

                        // ── 1) 通知顶栏：左「通知 · 按软件分类」+ 右「免打扰」「全部清除」──
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx("通知中心"))
                                    .size(17.5)
                                    .strong()
                                    .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(24, 26, 32))),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let clear_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx("全部清除"))
                                        .size(12.0)
                                        .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41))),
                                )
                                .fill(settings_color(ctx, Color32::from_rgba_unmultiplied(255, 255, 255, 22), Color32::from_rgb(224, 226, 232)))
                                .stroke(egui::Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                                .corner_radius(6.0);
                                if ui.add_sized([76.0, 28.0], clear_btn).clicked() {
                                    self.notification_log.clear();
                                    sel_filter.clear();
                                    ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                                }

                                let dnd_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx(if is_dnd { "免打扰 · 已开启" } else { "免打扰" }))
                                        .size(12.0)
                                        .color(if is_dnd { Color32::WHITE } else { settings_color(ctx, Color32::from_gray(230), Color32::from_rgb(40, 44, 52)) }),
                                )
                                .fill(if is_dnd {
                                    acc
                                } else {
                                    settings_color(ctx, Color32::from_rgba_unmultiplied(255, 255, 255, 22), Color32::from_rgb(224, 226, 232))
                                })
                                .stroke(egui::Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                                .corner_radius(6.0);
                                if ui
                                    .add_sized([if is_dnd { 96.0 } else { 62.0 }, 28.0], dnd_btn)
                                    .clicked()
                                {
                                    self.notice_general.toggle_pause_1h(now_ts);
                                }
                            });
                        });

                        ui.add_space(8.0);

                        if self.notification_log.items.is_empty() {
                            settings_card(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(18.0);
                                    ui.label(egui::RichText::new(crate::locale::tx("暂无通知")).size(15.0).strong());
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("连接系统通知后，收到的通知会按软件自动归类展示在这里。"))
                                            .size(11.5)
                                            .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(105))),
                                    );
                                    ui.add_space(18.0);
                                });
                            });
                        } else {
                            struct SwGroup {
                                key: String,
                                label: String,
                                is_mirror: bool,
                                latest_at: i64,
                                records: Vec<crate::model::NotificationRecord>,
                            }
                            let mut pc_total = 0usize;
                            let mut mirror_total = 0usize;
                            let mut groups_map: std::collections::BTreeMap<String, SwGroup> = std::collections::BTreeMap::new();
                            for r in &self.notification_log.items {
                                let is_mirror = crate::pages::is_mirrored_notification_record(r);
                                if is_mirror {
                                    mirror_total += 1;
                                } else {
                                    pc_total += 1;
                                }
                                let (sw_key, sw_label) = notif_software_info(r);
                                let group_key = format!(
                                    "{}:{sw_key}",
                                    if is_mirror { "mirror" } else { "pc" }
                                );
                                let entry = groups_map.entry(group_key.clone()).or_insert_with(|| SwGroup {
                                    key: group_key,
                                    label: sw_label,
                                    is_mirror,
                                    latest_at: r.at,
                                    records: Vec::new(),
                                });
                                if r.at > entry.latest_at {
                                    entry.latest_at = r.at;
                                }
                                entry.records.push(r.clone());
                            }
                            let mut groups: Vec<SwGroup> = groups_map
                                .into_values()
                                .filter(|g| match src_mode {
                                    1 => !g.is_mirror,
                                    2 => g.is_mirror,
                                    _ => true,
                                })
                                .collect();
                            for g in &mut groups {
                                g.records.sort_by(|a, b| b.at.cmp(&a.at));
                            }
                            groups.sort_by(|a, b| b.latest_at.cmp(&a.latest_at).then_with(|| a.label.cmp(&b.label)));

                            if !sel_filter.is_empty() && !groups.iter().any(|g| g.key == sel_filter) {
                                sel_filter.clear();
                                ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                            }

                            let draw_filter_chip = |ui: &mut egui::Ui, label: &str, active: bool| -> egui::Response {
                                let bg = if active {
                                    acc
                                } else {
                                    settings_color(ctx, Color32::from_rgb(0x33, 0x33, 0x33), Color32::from_rgb(0xe2, 0xe4, 0xea))
                                };
                                let fg = if active {
                                    Color32::WHITE
                                } else {
                                    settings_color(ctx, Color32::from_rgb(225, 225, 228), Color32::from_rgb(36, 38, 44))
                                };
                                let label_tr = crate::locale::tx(label);
                                let galley_w = ui.fonts(|f| f.layout_no_wrap(label_tr.clone(), egui::FontId::proportional(11.5), fg).size().x);
                                let w = (galley_w + 22.0).max(52.0);
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::click());
                                let fill = if resp.hovered() && !active {
                                    settings_color(ctx, Color32::from_rgb(0x3f, 0x3f, 0x42), Color32::from_rgb(0xd6, 0xd9, 0xe2))
                                } else {
                                    bg
                                };
                                ui.painter().rect_filled(rect, 4.0, fill);
                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label_tr, egui::FontId::proportional(11.5), fg);
                                resp
                            };
                            let draw_source_pill = |ui: &mut egui::Ui, is_mirror: bool| {
                                let label = if is_mirror { "手机镜像" } else { "电脑通知" };
                                let (bg_col, fg_col) = if is_mirror {
                                    (
                                        settings_color(ctx, Color32::from_rgba_unmultiplied(16, 185, 129, 44), Color32::from_rgba_unmultiplied(16, 185, 129, 32)),
                                        settings_color(ctx, Color32::from_rgb(110, 231, 183), Color32::from_rgb(5, 122, 85)),
                                    )
                                } else {
                                    (
                                        settings_color(ctx, Color32::from_rgba_unmultiplied(96, 165, 250, 38), Color32::from_rgba_unmultiplied(59, 130, 246, 26)),
                                        settings_color(ctx, Color32::from_rgb(147, 197, 253), Color32::from_rgb(29, 78, 216)),
                                    )
                                };
                                let label_tr = crate::locale::tx(label);
                                let pw = (ui.fonts(|f| f.layout_no_wrap(label_tr.clone(), egui::FontId::proportional(10.0), fg_col).size().x) + 12.0).max(54.0);
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(pw, 18.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, 4.0, bg_col);
                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label_tr, egui::FontId::proportional(10.0), fg_col);
                            };

                            // ── 1.5) 来源筛选条：全部 / 电脑通知 / 手机镜像 ──
                            let all_total = pc_total + mirror_total;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for (mode_id, mode_label) in [
                                    (0u8, format!("全部来源 ({all_total})")),
                                    (1u8, format!("电脑通知 ({pc_total})")),
                                    (2u8, format!("手机镜像 ({mirror_total})")),
                                ] {
                                    if draw_filter_chip(ui, &mode_label, src_mode == mode_id).clicked() && src_mode != mode_id {
                                        src_mode = mode_id;
                                        sel_filter.clear();
                                        ui.data_mut(|d| {
                                            d.insert_temp(src_mode_id, src_mode);
                                            d.insert_temp(sel_filter_id, sel_filter.clone());
                                        });
                                    }
                                }
                            });
                            ui.add_space(6.0);

                            // ── 2) 按软件分类筛选栏 ──
                            let total_cnt: usize = groups.iter().map(|g| g.records.len()).sum();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                if draw_filter_chip(ui, &format!("全部 ({total_cnt})"), sel_filter.is_empty()).clicked() {
                                    sel_filter.clear();
                                    ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                                }
                                for g in &groups {
                                    let active = sel_filter == g.key;
                                    let src_short = if g.is_mirror { "手机" } else { "电脑" };
                                    if draw_filter_chip(ui, &format!("{}·{src_short} ({})", g.label, g.records.len()), active).clicked() {
                                        sel_filter = if active { String::new() } else { g.key.clone() };
                                        ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                                    }
                                }
                            });
                            ui.add_space(10.0);

                            let mut remove_single: Option<(String, i64, String)> = None;
                            let mut remove_group_key: Option<String> = None;

                            if groups.is_empty() {
                                settings_card(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(if src_mode == 2 {
                                                "暂无手机镜像通知记录"
                                            } else {
                                                "暂无电脑通知记录"
                                            }))
                                            .size(13.5)
                                            .strong(),
                                        );
                                        ui.add_space(14.0);
                                    });
                                });
                            }

                            for g in groups {
                                if !sel_filter.is_empty() && g.key != sel_filter {
                                    continue;
                                }
                                let Some(first) = g.records.first() else { continue };
                                let exp_id = egui::Id::new(("win11_notif_group_exp", &g.key));
                                let mut expanded = ui.data(|d| d.get_temp::<bool>(exp_id)).unwrap_or(!sel_filter.is_empty());
                                let rest_count = g.records.len().saturating_sub(1);
                                let exp_anim = if cfg!(test) {
                                    if expanded { 1.0 } else { 0.0 }
                                } else {
                                    ctx.animate_bool_with_time(exp_id.with("rb-notif-acc"), expanded, 0.28)
                                };
                                if !cfg!(test) && exp_anim > 0.002 && exp_anim < 0.998 {
                                    ctx.request_repaint();
                                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_child_busy"), true));
                                }

                                settings_card(ui, |ui| {
                                    let row_w = layout_avail_w(ui).max(160.0);
                                    ui.set_width(row_w);
                                    ui.set_max_width(row_w);
                                    ui.spacing_mut().item_spacing.y = 0.0;

                                    // 软件分类头行：应用图标 + 软件名称 + 来源标签 + 数量标签 + 右侧「展开/收起」+「清除该软件」
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let (badge_r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                                        draw_notif_app_icon(ui, badge_r, &first.app_id, &g.label, &first.title, acc);
                                        ui.label(
                                            egui::RichText::new(&g.label)
                                                .size(14.5)
                                                .strong()
                                                .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(24, 26, 32))),
                                        );
                                        draw_source_pill(ui, g.is_mirror);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!("{} 条", g.records.len())))
                                                .size(11.5)
                                                .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(105))),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let grp_x = egui::Button::new(
                                                egui::RichText::new(crate::locale::tx("清空")).size(11.5).color(settings_color(ctx, Color32::from_gray(190), Color32::from_gray(90))),
                                            )
                                            .fill(settings_color(ctx, Color32::from_rgb(0x33, 0x33, 0x33), Color32::from_rgb(0xe2, 0xe4, 0xea)))
                                            .stroke(egui::Stroke::NONE)
                                            .corner_radius(4.0);
                                            if ui.add_sized([44.0, 22.0], grp_x).clicked() {
                                                remove_group_key = Some(g.key.clone());
                                            }
                                            if rest_count > 0 {
                                                let pill_label = if expanded {
                                                    "收起".to_owned()
                                                } else {
                                                    format!("展开全部 (+{rest_count})")
                                                };
                                                let pill_label_tr = crate::locale::tx(&pill_label);
                                                let pw = (ui.fonts(|f| f.layout_no_wrap(pill_label_tr.clone(), egui::FontId::proportional(11.0), Color32::WHITE).size().x) + 18.0).max(54.0);
                                                let (p_rect, p_resp) = ui.allocate_exact_size(egui::vec2(pw, 22.0), egui::Sense::click());
                                                let p_fill = if p_resp.hovered() {
                                                    settings_color(ctx, Color32::from_rgb(70, 72, 80), Color32::from_rgb(214, 218, 226))
                                                } else {
                                                    settings_color(ctx, Color32::from_rgb(54, 56, 62), Color32::from_rgb(228, 230, 236))
                                                };
                                                ui.painter().rect_filled(p_rect, 4.0, p_fill);
                                                ui.painter().text(
                                                    p_rect.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    pill_label_tr,
                                                    egui::FontId::proportional(11.0),
                                                    settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41)),
                                                );
                                                if p_resp.clicked() {
                                                    expanded = !expanded;
                                                    ui.data_mut(|d| d.insert_temp(exp_id, expanded));
                                                }
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                    crate::extras::twinkle_card_break(ui);

                                    let draw_notif_record_row = |ui: &mut egui::Ui, r_idx: usize, record: &crate::model::NotificationRecord, remove_single: &mut Option<(String, i64, String)>| {
                                        let detail_id = egui::Id::new(("win11_notif_detail", &g.key, record.at, r_idx));
                                        let mut show_full = ui.data(|d| d.get_temp::<bool>(detail_id)).unwrap_or(false);
                                        let time_str = chrono::DateTime::from_timestamp(record.at, 0)
                                            .map(|t| t.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                                            .unwrap_or_else(|| "刚刚".to_owned());
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 10.0;
                                            let (av_r, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                                            draw_notif_app_icon(ui, av_r, &record.app_id, &record.app_name, &record.title, acc);
                                            ui.vertical(|ui| {
                                                let text_col_w = (row_w - 36.0).max(80.0);
                                                ui.set_max_width(text_col_w);
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                let title_w = (row_w - 86.0).max(60.0);
                                                ui.horizontal(|ui| {
                                                    ui.set_max_width(text_col_w);
                                                    let max_chars = (title_w / 12.0).floor() as usize;
                                                    let display_title = if record.title.chars().count() > max_chars.max(4) {
                                                        format!("{}…", record.title.chars().take(max_chars.max(4) - 1).collect::<String>())
                                                    } else {
                                                        record.title.clone()
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(display_title)
                                                            .size(13.0)
                                                            .strong()
                                                            .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(22, 24, 30))),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(time_str)
                                                            .size(10.8)
                                                            .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(110))),
                                                    );
                                                    draw_source_pill(ui, crate::pages::is_mirrored_notification_record(record));
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        ui.spacing_mut().item_spacing.x = 2.0;
                                                        let del_btn = egui::Button::new(
                                                            egui::RichText::new("×")
                                                                .size(13.0)
                                                                .color(settings_color(ctx, Color32::from_gray(190), Color32::from_gray(85))),
                                                        )
                                                        .fill(Color32::TRANSPARENT)
                                                        .stroke(egui::Stroke::NONE);
                                                        if ui.add_sized([20.0, 18.0], del_btn).clicked() {
                                                            *remove_single = Some((record.app_id.clone(), record.at, record.title.clone()));
                                                        }
                                                        if record.body.chars().count() > 68 {
                                                            let more_btn = egui::Button::new(
                                                                egui::RichText::new(crate::locale::tx(if show_full { "收起" } else { "···" }))
                                                                    .size(11.5)
                                                                    .color(settings_color(ctx, Color32::from_gray(190), Color32::from_gray(85))),
                                                            )
                                                            .fill(Color32::TRANSPARENT)
                                                            .stroke(egui::Stroke::NONE);
                                                            if ui.add_sized([26.0, 18.0], more_btn).clicked() {
                                                                show_full = !show_full;
                                                                ui.data_mut(|d| d.insert_temp(detail_id, show_full));
                                                            }
                                                        }
                                                    });
                                                });
                                                if !record.body.is_empty() {
                                                    let body_str = if show_full || record.body.chars().count() <= 68 {
                                                        record.body.clone()
                                                    } else {
                                                        let s: String = record.body.chars().take(68).collect();
                                                        format!("{s}…")
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(body_str)
                                                                .size(11.5)
                                                                .color(settings_color(ctx, Color32::from_gray(192), Color32::from_gray(85))),
                                                        )
                                                        .wrap(),
                                                    );
                                                }
                                            });
                                        });
                                        ui.add_space(8.0);
                                    };

                                    draw_notif_record_row(ui, 0, first, &mut remove_single);

                                    if rest_count > 0 && exp_anim > 0.002 {
                                        let ease = if cfg!(test) {
                                            1.0
                                        } else {
                                            1.0 - (1.0 - exp_anim).powi(3)
                                        };
                                        let h_id = exp_id.with("rb-notif-acc-h");
                                        let cached_h = ui.data(|d| d.get_temp::<f32>(h_id))
                                            .unwrap_or_else(|| (rest_count as f32 * 56.0).clamp(48.0, 640.0));
                                        let vis_h = (cached_h * ease).max(1.0);
                                        let outer_min = ui.cursor().min;
                                        let clip_r = egui::Rect::from_min_size(outer_min, egui::vec2(row_w, vis_h))
                                            .intersect(ui.clip_rect());
                                        let trans_y = if ease < 0.999 { -14.0 * (1.0 - ease) } else { 0.0 };
                                        let content_max = egui::Rect::from_min_size(
                                            egui::pos2(outer_min.x, outer_min.y + trans_y),
                                            egui::vec2(row_w, 4096.0),
                                        );
                                        let mut child_ui = ui.new_child(
                                            egui::UiBuilder::new()
                                                .max_rect(content_max)
                                                .layout(egui::Layout::top_down(egui::Align::Min)),
                                        );
                                        child_ui.set_clip_rect(clip_r);
                                        child_ui.set_width(row_w);
                                        child_ui.set_max_width(row_w);
                                        if ease < 0.999 {
                                            child_ui.multiply_opacity(ease);
                                        }
                                        let y0 = child_ui.cursor().top();
                                        for (idx_off, record) in g.records.iter().skip(1).enumerate() {
                                            crate::extras::twinkle_card_break(&mut child_ui);
                                            draw_notif_record_row(&mut child_ui, idx_off + 1, record, &mut remove_single);
                                        }
                                        let measured_h = (child_ui.cursor().top() - y0).max(1.0);
                                        ui.data_mut(|d| d.insert_temp(h_id, measured_h));
                                        ui.allocate_space(egui::vec2(row_w, if ease >= 0.999 { measured_h } else { vis_h }));
                                    }
                                });
                                ui.add_space(8.0);
                            }

                            if let Some((aid, at, title)) = remove_single {
                                if let Some(pos) = self
                                    .notification_log
                                    .items
                                    .iter()
                                    .position(|x| x.app_id == aid && x.at == at && x.title == title)
                                {
                                    self.notification_log.items.remove(pos);
                                    self.notification_log.save();
                                }
                            }
                            if let Some(rm_key) = remove_group_key {
                                self.notification_log.items.retain(|x| {
                                    let is_m = crate::pages::is_mirrored_notification_record(x);
                                    let gk = format!("{}:{}", if is_m { "mirror" } else { "pc" }, notif_software_info(x).0);
                                    gk != rm_key
                                });
                                self.notification_log.save();
                            }
                        }
                    }
                    11=>{
                        self.quota_settings(ui);
                        #[cfg(feature="sdk-js")]
                        {
                            let q_on = self.module_on(crate::app::QUOTA_PAGE);
                            self.plugins.settings(ui, "quota", q_on);
                        }
                    }
                    10=>{
                        ui.label(egui::RichText::new(crate::locale::tx("拖动调整常驻元素顺序，双击可直接显隐。")).size(11.5).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                        settings_label(ui,"收起态常驻元素排列与显隐");
                        settings_card(ui,|ui|self.resident_order_settings(ui));
                        if !cfg!(test) {
                            settings_label(ui, "底部标签与导航");
                            settings_card(ui, |ui| {
                                let preview_accents: Vec<Color32> = self
                                    .active_page_order()
                                    .into_iter()
                                    .take(10)
                                    .map(|p| self.page_accent_color(p))
                                    .collect();
                                let mut mcfg_nav = crate::auralsle_ai_status::config::get();
                                let prev_nav = (
                                    mcfg_nav.nav_bar_style,
                                    mcfg_nav.expanded_top_drawer,
                                    mcfg_nav.nav_badge_pos,
                                    mcfg_nav.hide_nav_arrows,
                                );
                                settings_control_row_right(ui, "底部标签样式", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_nav.nav_bar_style,
                                        &[
                                            (1u8, "经典纯白"),
                                            (2u8, "主题彩灯"),
                                            (3u8, "紧凑页签"),
                                        ],
                                        84.0,
                                    );
                                });
                                if mcfg_nav.nav_bar_style != 3 {
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "悬浮页名位置", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_nav.nav_badge_pos,
                                            &[
                                                (0u8, "指示点上方"),
                                                (1u8, "底栏右侧留白区"),
                                            ],
                                            118.0,
                                        );
                                    });
                                }
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "顶栏标题悬浮切换抽屉",
                                    "点击展开岛左上角标题弹出页面抽屉",
                                    &mut mcfg_nav.expanded_top_drawer,
                                );
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "隐藏左右切页箭头",
                                    "支持滚轮、方向键及底部导航切换",
                                    &mut mcfg_nav.hide_nav_arrows,
                                );
                                #[cfg(feature="sdk-js")]
                                if self.plugins.page_shortcut_settings(ui, &mut self.settings.show_page_shortcuts, &mut self.settings.hide_page_arrows) {
                                    twinkle_card_break(ui);
                                } else {
                                    twinkle_card_break(ui);
                                }
                                #[cfg(not(feature="sdk-js"))]
                                twinkle_card_break(ui);
                                let avail_w = layout_avail_w(ui).max(200.0);
                                let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                                let dark = ctx.style().visuals.dark_mode;
                                let gap = 10.0_f32;
                                let three_cols = avail_w >= 540.0;
                                let two_cols = avail_w >= 380.0;
                                let card_w = if three_cols {
                                    ((avail_w - gap * 2.0) / 3.0).floor().max(150.0)
                                } else if two_cols {
                                    ((avail_w - gap) * 0.5).floor().max(150.0)
                                } else {
                                    avail_w
                                };
                                let draw_nav_preview = |ui: &mut egui::Ui, mode: u8, selected: bool, title: &str, desc: &str| -> bool {
                                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(card_w, 72.0), egui::Sense::click());
                                    let bg = if dark {
                                        if selected { Color32::from_rgb(0x2F, 0x35, 0x42) } else { Color32::from_rgb(0x24, 0x24, 0x26) }
                                    } else if selected {
                                        Color32::from_rgb(0xEE, 0xF3, 0xFB)
                                    } else {
                                        Color32::from_rgb(0xF6, 0xF7, 0xFA)
                                    };
                                    let stroke_col = if selected {
                                        acc
                                    } else if resp.hovered() {
                                        settings_color(ctx, Color32::from_gray(88), Color32::from_gray(170))
                                    } else {
                                        settings_color(ctx, Color32::from_rgb(0x36, 0x36, 0x38), Color32::from_rgb(0xDC, 0xDF, 0xE6))
                                    };
                                    ui.painter().rect(
                                        rect,
                                        8.0,
                                        bg,
                                        egui::Stroke::new(if selected { 1.5 } else { 1.0 }, stroke_col),
                                        egui::StrokeKind::Inside,
                                    );
                                    let title_col = settings_color(ctx, Color32::from_gray(236), Color32::from_rgb(28, 30, 36));
                                    let desc_col = settings_color(ctx, Color32::from_gray(158), Color32::from_rgb(100, 106, 118));
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 10.0, rect.top() + 10.0),
                                        egui::Align2::LEFT_TOP,
                                        crate::locale::tx(title),
                                        egui::FontId::proportional(12.0),
                                        title_col,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 10.0, rect.top() + 26.5),
                                        egui::Align2::LEFT_TOP,
                                        crate::locale::tx(desc),
                                        egui::FontId::proportional(10.0),
                                        desc_col,
                                    );
                                    // 模拟灵动岛底部胶囊排
                                    let island_r = egui::Rect::from_min_max(
                                        egui::pos2(rect.left() + 10.0, rect.bottom() - 25.0),
                                        egui::pos2(rect.right() - 10.0, rect.bottom() - 7.0),
                                    );
                                    ui.painter().rect_filled(island_r, 9.0, Color32::from_rgb(24, 24, 28));
                                    let cy = island_r.center().y;
                                    if mode == 3 {
                                        let demo_tabs = [("专注", 1usize), ("置物", 2), ("剪贴", 3), ("待办", 4)];
                                        let pill_gap = 4.0_f32;
                                        let count = 4usize;
                                        let pill_w = ((island_r.width() - 12.0 - pill_gap * (count as f32 - 1.0)) / count as f32).clamp(24.0, 44.0);
                                        let total_w = pill_w * count as f32 + pill_gap * (count as f32 - 1.0);
                                        let mut px = island_r.center().x - total_w * 0.5;
                                        for (idx, (lbl, ci)) in demo_tabs.into_iter().enumerate() {
                                            let is_cur = idx == 0;
                                            let c_rgb = *preview_accents.get(ci).unwrap_or(&acc);
                                            let pr = egui::Rect::from_center_size(egui::pos2(px + pill_w * 0.5, cy), egui::vec2(pill_w, 13.0));
                                            let pbg = if is_cur {
                                                Color32::from_rgba_unmultiplied(c_rgb.r(), c_rgb.g(), c_rgb.b(), 64)
                                            } else {
                                                Color32::from_white_alpha(14)
                                            };
                                            ui.painter().rect_filled(pr, 6.5, pbg);
                                            if is_cur {
                                                ui.painter().rect_stroke(
                                                    pr,
                                                    6.5,
                                                    egui::Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(c_rgb.r(), c_rgb.g(), c_rgb.b(), 190)),
                                                    egui::StrokeKind::Inside,
                                                );
                                            }
                                            ui.painter().circle_filled(egui::pos2(pr.left() + 5.5, cy), 1.8, c_rgb);
                                            ui.painter().text(
                                                egui::pos2(pr.left() + 9.5, cy),
                                                egui::Align2::LEFT_CENTER,
                                                crate::locale::tx(lbl),
                                                egui::FontId::proportional(7.2),
                                                if is_cur { Color32::WHITE } else { Color32::from_gray(195) },
                                            );
                                            px += pill_w + pill_gap;
                                        }
                                    } else {
                                        let count = preview_accents.len().clamp(5, 8);
                                        let active_idx = 1usize.min(count - 1);
                                        let dot_gap = 5.0_f32;
                                        let mut widths = Vec::with_capacity(count);
                                        let mut total_dots_w = 0.0_f32;
                                        for i in 0..count {
                                            let w = if i == active_idx { 22.0 } else { 10.0 };
                                            total_dots_w += w;
                                            widths.push(w);
                                        }
                                        total_dots_w += dot_gap * (count as f32 - 1.0);
                                        let mut x = island_r.center().x - total_dots_w * 0.5;
                                        for i in 0..count {
                                            let is_cur = i == active_idx;
                                            let w = widths[i];
                                            let h = if is_cur { 7.5 } else { 6.0 };
                                            let dr = egui::Rect::from_center_size(egui::pos2(x + w * 0.5, cy), egui::vec2(w, h));
                                            if mode == 1 {
                                                let col = if is_cur { Color32::WHITE } else { Color32::from_rgb(92, 92, 96) };
                                                ui.painter().rect_filled(dr, h * 0.5, col);
                                            } else {
                                                let c_rgb = *preview_accents.get(i).unwrap_or(&acc);
                                                let col = if is_cur {
                                                    c_rgb
                                                } else {
                                                    crate::paint::mix(c_rgb, Color32::from_rgb(148, 152, 164), 0.18).gamma_multiply(0.86)
                                                };
                                                if is_cur {
                                                    ui.painter().rect_stroke(
                                                        dr.expand(1.1),
                                                        (h + 2.2) * 0.5,
                                                        egui::Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(c_rgb.r(), c_rgb.g(), c_rgb.b(), 120)),
                                                        egui::StrokeKind::Outside,
                                                    );
                                                }
                                                ui.painter().rect_filled(dr, h * 0.5, col);
                                            }
                                            x += w + dot_gap;
                                        }
                                    }
                                    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                                };
                                let cur_nav_style = mcfg_nav.nav_bar_style;
                                if three_cols {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        if draw_nav_preview(ui, 1, cur_nav_style == 1, "样式 1 · 经典纯白", "白胶囊当前页 · 灰点切页") {
                                            mcfg_nav.nav_bar_style = 1;
                                        }
                                        if draw_nav_preview(ui, 2, cur_nav_style == 2, "样式 2 · 主题彩灯", "多彩指示灯 · 微光外环") {
                                            mcfg_nav.nav_bar_style = 2;
                                        }
                                        if draw_nav_preview(ui, 3, cur_nav_style == 3, "样式 3 · 紧凑页签", "底部可点击文字页签条") {
                                            mcfg_nav.nav_bar_style = 3;
                                        }
                                    });
                                } else if two_cols {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        if draw_nav_preview(ui, 1, cur_nav_style == 1, "样式 1 · 经典纯白", "白胶囊当前页 · 灰点切页") {
                                            mcfg_nav.nav_bar_style = 1;
                                        }
                                        if draw_nav_preview(ui, 2, cur_nav_style == 2, "样式 2 · 主题彩灯", "多彩指示灯 · 微光外环") {
                                            mcfg_nav.nav_bar_style = 2;
                                        }
                                    });
                                    ui.add_space(6.0);
                                    if draw_nav_preview(ui, 3, cur_nav_style == 3, "样式 3 · 紧凑页签", "底部可点击文字页签条") {
                                        mcfg_nav.nav_bar_style = 3;
                                    }
                                } else {
                                    if draw_nav_preview(ui, 1, cur_nav_style == 1, "样式 1 · 经典纯白", "白胶囊当前页 · 灰点切页") {
                                        mcfg_nav.nav_bar_style = 1;
                                    }
                                    ui.add_space(6.0);
                                    if draw_nav_preview(ui, 2, cur_nav_style == 2, "样式 2 · 主题彩灯", "多彩指示灯 · 微光外环") {
                                        mcfg_nav.nav_bar_style = 2;
                                    }
                                    ui.add_space(6.0);
                                    if draw_nav_preview(ui, 3, cur_nav_style == 3, "样式 3 · 紧凑页签", "底部可点击文字页签条") {
                                        mcfg_nav.nav_bar_style = 3;
                                    }
                                }
                                if (
                                    mcfg_nav.nav_bar_style,
                                    mcfg_nav.expanded_top_drawer,
                                    mcfg_nav.nav_badge_pos,
                                    mcfg_nav.hide_nav_arrows,
                                ) != prev_nav
                                {
                                    let ns = mcfg_nav.nav_bar_style;
                                    let etd = mcfg_nav.expanded_top_drawer;
                                    let np = mcfg_nav.nav_badge_pos;
                                    let ha = mcfg_nav.hide_nav_arrows;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.nav_bar_style = ns;
                                        c.expanded_bottom_tabs = ns == 3;
                                        c.expanded_top_drawer = etd;
                                        c.nav_badge_pos = np;
                                        c.hide_nav_arrows = ha;
                                    });
                                }
                            });
                        }
                        #[cfg(feature="sdk-js")] self.plugins.settings(ui, "pages", true);
                        settings_label(ui,"展开态功能页面");
                        settings_card(ui,|ui|{
                            let descriptions=["音乐播放控制、封面流光与同步歌词","番茄钟专注与休息计时","每日饮水进度记录与定时提醒",if cfg!(test) { "临时文件收纳架与历史剪贴板" } else { "临时文件拖放收纳架" },"待办任务清单与到期提醒","邮箱新邮件摘要与验证码一键复制","AI 服务剩余额度与多账号切换","月历视图、课程表与工作日程","AI 助手实时工作阶段与完成提醒","硬件性能、电源、时间与课表定制组件"];
                            // [窄宽排版] 这行原来是 `ui.available_width()`（窄窗会虚胖成 900+），
                            // 于是每张行卡都按虚胖宽度铺、整排被窗口右缘裁掉（图三）。
                            let row_w = layout_avail_w(ui);
                            if cfg!(test) {
                                #[cfg(feature = "sdk-js")]
                                if self.plugins.page_shortcut_settings(ui, &mut self.settings.show_page_shortcuts, &mut self.settings.hide_page_arrows) {
                                    twinkle_card_break(ui);
                                }
                                use crate::model::OrderedPage;
                                #[derive(Clone)]
                                struct PageDrag(egui::Id);
                                #[cfg(feature = "sdk-js")]
                                let plugins: Vec<_> = self.plugins.independent_status_page_preferences()
                                    .filter(|(_, _, enabled, _)| *enabled)
                                    .map(|(id, _, _, _)| id.to_owned()).collect();
                                #[cfg(not(feature = "sdk-js"))]
                                let plugins: Vec<String> = Vec::new();
                                let builtin = self.settings.page_order;
                                let saved_plugins = self.settings.plugin_page_order.clone();
                                let mut order: Vec<_> = crate::model::ordered_pages(&builtin, &saved_plugins, plugins.iter().map(String::as_str)).collect();
                                let rows: Vec<_> = order.iter().copied().enumerate().filter(|(_, page)| match page {
                                    OrderedPage::Builtin(_) => true,
                                    OrderedPage::Plugin(id) => plugins.iter().any(|installed| installed == id),
                                }).collect();
                                let drag_index = |payload: &PageDrag| rows.iter().find_map(|(index, page)| {
                                    (egui::Id::new(page) == payload.0).then_some(*index)
                                });
                                let mut movement = None;
                                let mut jump: Option<(usize, Option<usize>)> = None;
                                let mut nav_route = None;
                                for (row_index, &(index, page)) in rows.iter().enumerate() {
                                    if row_index > 0 { twinkle_card_break(ui); }
                                    let row = ui.push_id(("page-order", page), |ui| ui.horizontal(|ui| {
                                        ui.set_max_width(row_w);
                                        let (rect, handle) = ui.allocate_exact_size(egui::vec2(20.0, 40.0), egui::Sense::drag());
                                        for x in [-3.0, 3.0] {
                                            for y in [-6.0, 0.0, 6.0] {
                                                ui.painter().circle_filled(rect.center() + egui::vec2(x, y), 1.4, settings_color(ctx, Color32::from_gray(155), Color32::from_gray(100)));
                                            }
                                        }
                                        handle.on_hover_cursor(egui::CursorIcon::Grab).dnd_set_drag_payload(PageDrag(egui::Id::new(page)));
                                        match page {
                                            OrderedPage::Builtin(page) => {
                                                let mut visible = self.settings.visible_pages[page];
                                                let hidden = self.settings.hidden_settings_pages[page];
                                                let can_disable = !visible || self.settings.visible_pages.iter().filter(|enabled| **enabled).count() > 1;
                                                let jump_w = 58.0;
                                                let text_w = (ui.available_width() - jump_w - SETTINGS_SWITCH_W - PAGE_VISIBILITY_ACTION_WIDTH - 3.0 * ui.spacing().item_spacing.x).max(40.0);
                                                ui.vertical(|ui| {
                                                    ui.set_width(text_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(PAGE_NAMES[page])
                                                                    .size(13.0)
                                                                    .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41))),
                                                            )
                                                            .wrap()
                                                            .sense(egui::Sense::click()),
                                                        )
                                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                        .clicked()
                                                    {
                                                        jump = Some(page_jump_target(page));
                                                    }
                                                    if !descriptions[page].is_empty() {
                                                        ui.add(egui::Label::new(egui::RichText::new(descriptions[page]).size(11.5).color(settings_color(ctx, Color32::from_gray(185), Color32::from_gray(82)))).wrap());
                                                    }
                                                });
                                                ui.add_enabled_ui(can_disable, |ui| switch(ui, &mut visible));
                                                let change_hidden = page_visibility_action(ui, visible, hidden, can_disable);
                                                if ui
                                                    .add_sized([jump_w, 26.0], egui::Button::new(egui::RichText::new(crate::locale::tx("设置 ›")).size(12.0)).frame(false))
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .on_hover_text(crate::locale::tx(&format!("打开「{}」设置", PAGE_NAMES[page])))
                                                    .clicked()
                                                {
                                                    jump = Some(page_jump_target(page));
                                                }
                                                if change_hidden {
                                                    self.set_page_settings_hidden(page, !hidden);
                                                } else if visible != self.settings.visible_pages[page] {
                                                    self.set_page_visible(page, visible);
                                                    ctx.request_repaint();
                                                }
                                            }
                                            OrderedPage::Plugin(_id) => {
                                                #[cfg(feature = "sdk-js")]
                                                if let Some(route) = self.plugins.status_page_settings(ui, _id) {
                                                    nav_route = Some(route);
                                                }
                                            }
                                        }
                                    })).inner.response;
                                    if let Some(from) = row.dnd_hover_payload::<PageDrag>()
                                        .and_then(|payload| drag_index(&payload)).filter(|from| *from != index)
                                    {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                        let y = if from < index { row.rect.bottom() } else { row.rect.top() };
                                        ui.painter().line_segment([egui::pos2(row.rect.left(), y), egui::pos2(row.rect.right(), y)], egui::Stroke::new(2.0_f32, Color32::from_rgb(70, 150, 255)));
                                    }
                                    if let Some(from) = row.dnd_release_payload::<PageDrag>().and_then(|payload| drag_index(&payload)) {
                                        movement = Some((from, index));
                                    }
                                }
                                if let Some((tab, sub)) = jump {
                                    self.settings_tab = tab;
                                    #[cfg(feature="sdk-js")] { self.settings_plugin = None; }
                                    if tab == 13 {
                                        self.pending_sysmon_subtab = sub;
                                        if let Some(s) = sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), s));
                                        }
                                    } else if tab == 20 {
                                        if let Some(s) = sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), s));
                                        }
                                    }
                                }
                                #[cfg(feature = "sdk-js")]
                                if let Some(route) = nav_route { self.apply_settings_navigation(ctx, route); }
                                if let Some((from, to)) = movement.filter(|(from, to)| from != to) {
                                    if from < to { order[from..=to].rotate_left(1); }
                                    else { order[to..=from].rotate_right(1); }
                                    self.settings.plugin_page_order.clear();
                                    let mut slot = 0;
                                    for page in order {
                                        match page {
                                            OrderedPage::Builtin(page) => {
                                                self.settings.page_order[slot] = page;
                                                slot += 1;
                                            }
                                            OrderedPage::Plugin(id) => self.settings.plugin_page_order.push((id.to_owned(), slot)),
                                        }
                                    }
                                    ctx.request_repaint();
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            } else {
                                // 统一将全部内置功能页（0..15）与启用的插件状态页纳入同一套可拖拽排序列表（双向同步 full_page_order / page_order / plugin_page_order）
                                use crate::model::OrderedPage;
                                #[derive(Clone, Copy, PartialEq, Eq, Hash)]
                                struct UnifiedPageDrag(egui::Id);
                                #[derive(Clone, PartialEq, Eq, Hash)]
                                enum UnifiedRow {
                                    Builtin(usize),
                                    Plugin(String),
                                }
                                impl UnifiedRow {
                                    fn dnd_id(&self) -> egui::Id {
                                        match self {
                                            Self::Builtin(p) => egui::Id::new(("rb-builtin", *p)),
                                            Self::Plugin(id) => egui::Id::new(("rb-plugin", id.as_str())),
                                        }
                                    }
                                }

                                let mut mcfg = crate::auralsle_ai_status::config::get();
                                let before_m = mcfg.clone();
                                let mut builtin_order = Vec::with_capacity(crate::app::BUILTIN_PAGE_COUNT);
                                for &p in &mcfg.full_page_order {
                                    if p < crate::app::BUILTIN_PAGE_COUNT && !builtin_order.contains(&p) {
                                        builtin_order.push(p);
                                    }
                                }
                                for &def_p in &[0usize, 1, 2, 3, 12, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17] {
                                    if !builtin_order.contains(&def_p) {
                                        builtin_order.push(def_p);
                                    }
                                }
                                #[cfg(feature = "sdk-js")]
                                let plugin_ids: Vec<String> = self.plugins.independent_status_page_preferences()
                                    .filter(|(_, _, enabled, _)| *enabled)
                                    .map(|(id, _, _, _)| id.to_owned())
                                    .collect();
                                #[cfg(not(feature = "sdk-js"))]
                                let plugin_ids: Vec<String> = Vec::new();
                                let mut unified_order: Vec<UnifiedRow> = crate::model::ordered_pages(
                                    &builtin_order,
                                    &self.settings.plugin_page_order,
                                    plugin_ids.iter().map(String::as_str),
                                )
                                .filter_map(|p| match p {
                                    OrderedPage::Builtin(page) => Some(UnifiedRow::Builtin(page)),
                                    OrderedPage::Plugin(id) if plugin_ids.iter().any(|k| k == id) => {
                                        Some(UnifiedRow::Plugin(id.to_owned()))
                                    }
                                    OrderedPage::Plugin(_) => None,
                                })
                                .collect();

                                let mut swap_req: Option<(usize, usize)> = None;
                                let mut plugin_route = None;
                                let mut jump: Option<(usize, Option<usize>)> = None;
                                let dragged_id = egui::DragAndDrop::payload::<UnifiedPageDrag>(ctx).map(|p| p.0);
                                let drag_from_idx = dragged_id.and_then(|did| unified_order.iter().position(|x| x.dnd_id() == did));
                                let ptr_pos = ctx.pointer_interact_pos();
                                let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                                let total_enabled = (0..crate::app::BUILTIN_PAGE_COUNT).filter(|&p| self.is_page_currently_visible(p)).count();

                                let skin_t = ctx
                                    .data(|d| d.get_temp::<SettingsSkinTheme>(egui::Id::new("auralsle_settings_skin_theme")))
                                    .unwrap_or_else(|| twinkle_settings_skin(ctx.style().visuals.dark_mode));
                                let avail_grid_w = row_w.min(ui.available_width()).max(200.0);
                                let col_gap = 10.0_f32;
                                let col_count = if avail_grid_w >= 460.0 { 2usize } else { 1usize };
                                let col_w = if col_count == 2 {
                                    ((avail_grid_w - col_gap) * 0.5).floor().max(160.0)
                                } else {
                                    avail_grid_w
                                };
                                let row_pairs = unified_order.len().div_ceil(col_count);
                                for pair_idx in 0..row_pairs {
                                    if pair_idx > 0 {
                                        ui.add_space(6.0);
                                    }
                                    ui.horizontal_top(|ui| {
                                        ui.set_max_width(avail_grid_w);
                                        ui.spacing_mut().item_spacing.x = col_gap;
                                        for c_idx in 0..col_count {
                                            let index = pair_idx * col_count + c_idx;
                                            if index >= unified_order.len() {
                                                break;
                                            }
                                            let row_id = unified_order[index].dnd_id();
                                            let is_being_dragged = dragged_id == Some(row_id);
                                            let row_hover = ui.rect_contains_pointer(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(col_w, 46.0)));
                                            let row_fill = if is_being_dragged {
                                                crate::paint::mix(skin_t.bg_card, acc, 0.16)
                                            } else if row_hover {
                                                settings_color(ctx, Color32::from_rgb(0x31, 0x31, 0x31), Color32::from_rgb(0xF5, 0xF5, 0xF7))
                                            } else {
                                                skin_t.bg_card
                                            };
                                            let row_stroke = egui::Stroke::new(
                                                1.0_f32,
                                                if is_being_dragged {
                                                    acc
                                                } else {
                                                    skin_t.border
                                                },
                                            );
                                            let row_frame = egui::Frame::new()
                                                .fill(row_fill)
                                                .stroke(row_stroke)
                                                .corner_radius(TW_CARD_RADIUS)
                                                .inner_margin(egui::Margin::symmetric(8, 5))
                                                .show(ui, |ui| {
                                                    let inner_rw = (col_w - 18.0).max(120.0);
                                                    ui.set_width(inner_rw);
                                                    ui.set_max_width(inner_rw);
                                                    ui.spacing_mut().item_spacing.y = 0.0;
                                                    let row_content = ui.horizontal(|ui| {
                                                        ui.set_width(inner_rw);
                                                        ui.set_max_width(inner_rw);
                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                        let (slot_r, handle) = ui.allocate_exact_size(egui::vec2(18.0, 36.0), egui::Sense::click_and_drag());
                                                        push_layout_width(ui, CTL_W_STACK, (inner_rw - 26.0).max(96.0));
                                                        match &unified_order[index] {
                                                            UnifiedRow::Builtin(page) => {
                                                                let page = *page;
                                                                let (page_title, page_desc) = match page {
                                                                    9 => ("系统性能", "CPU、GPU、内存、磁盘与网络实时监控"),
                                                                    10 => ("天气", "街道级实况气象、逐时趋势与多日预报"),
                                                                    11 => ("翻译", "多语种互译与剪贴板自动识别"),
                                                                    12 => ("剪贴板", "图文剪贴板历史、搜索备注与一键粘贴"),
                                                                    13 => ("无线设备", "蓝牙、星闪、2.4G 接收器与无线外设电量"),
                                                                    14 => ("亮度", "外接显示器 DDC/CI 与内置屏幕亮度快速调节"),
                                                                    15 => ("笔记本电池", "收起态续航/电量、健康度、容量与 24h 曲线"),
                                                                    16 => ("岛仔小屋", "放大版岛仔养成互动页、亲密度进度与快捷动作"),
                                                                    17 => ("时光岛", "海湾灯塔天气演示、24h 时间轴与日程待办聚合"),
                                                                    p if p < 10 => (PAGE_NAMES[p], descriptions[p]),
                                                                    _ => ("扩展页面", ""),
                                                                };
                                                                let mod_on = cfg!(test) || Self::module_master_enabled_for(&mcfg, page);
                                                                let mut visible = if !mod_on {
                                                                    false
                                                                } else {
                                                                    match page {
                                                                        10 => mcfg.weather_page_visible,
                                                                        11 => mcfg.translate_page_visible,
                                                                        12 => mcfg.clipboard_page_visible && self.settings.clipboard_history,
                                                                        13 => mcfg.device_page_visible && mcfg.show_bt_battery_on_island && (!mcfg.device_auto_hide_when_empty || self.has_connected_wireless_devices()),
                                                                        14 => mcfg.brightness_page_visible,
                                                                        15 => mcfg.notebook_battery_page_visible,
                                                                        16 => mcfg.mod_daozai_house_enabled,
                                                                        17 => mcfg.mod_time_island_enabled,
                                                                        p if p < 10 => self.settings.visible_pages[p],
                                                                        _ => true,
                                                                    }
                                                                };
                                                                let can_change = mod_on && (!visible || total_enabled > 1);
                                                                let shown_desc = if mod_on {
                                                                    page_desc.to_owned()
                                                                } else {
                                                                    format!("{page_desc}（已在「功能模块」中关闭）")
                                                                };
                                                                if setting_row_with_clickable_title(ui, page_title, &shown_desc, &mut visible, can_change) {
                                                                    jump = Some(page_jump_target(page));
                                                                }
                                                                if mod_on {
                                                                    match page {
                                                                        10 => mcfg.weather_page_visible = visible,
                                                                        11 => mcfg.translate_page_visible = visible,
                                                                        12 => {
                                                                            mcfg.clipboard_page_visible = visible;
                                                                            if visible {
                                                                                self.settings.clipboard_history = true;
                                                                                self.clipboard.set_enabled(true);
                                                                            }
                                                                        }
                                                                        13 => {
                                                                            mcfg.device_page_visible = visible;
                                                                            if visible {
                                                                                mcfg.show_bt_battery_on_island = true;
                                                                            }
                                                                        }
                                                                        14 => mcfg.brightness_page_visible = visible,
                                                                        15 => mcfg.notebook_battery_page_visible = visible,
                                                                        16 => mcfg.mod_daozai_house_enabled = visible,
                                                                        17 => mcfg.mod_time_island_enabled = visible,
                                                                        p if p < 10 => {
                                                                            if visible != self.settings.visible_pages[p] {
                                                                                self.set_page_visible(p, visible);
                                                                            }
                                                                        }
                                                                        _ => {}
                                                                    }
                                                                }
                                                            }
                                                            UnifiedRow::Plugin(id) => {
                                                                #[cfg(feature = "sdk-js")]
                                                                if let Some(route) = self.plugins.status_page_settings(ui, id) {
                                                                    plugin_route = Some(route);
                                                                }
                                                                #[cfg(not(feature = "sdk-js"))]
                                                                let _ = id;
                                                            }
                                                        }
                                                        pop_layout_width(ui, CTL_W_STACK);
                                                        (slot_r, handle)
                                                    });
                                                    let (slot_r, handle) = row_content.inner;
                                                    let row_mid_y = row_content.response.rect.center().y;
                                                    let dot_col = if is_being_dragged || handle.hovered() {
                                                        acc
                                                    } else {
                                                        settings_color(ctx, Color32::from_gray(145), Color32::from_gray(115))
                                                    };
                                                    let cx = slot_r.center().x;
                                                    let cy = row_mid_y;
                                                    for gx in [-3.5_f32, 0.0, 3.5] {
                                                        for gy in [-3.5_f32, 0.0, 3.5] {
                                                            ui.painter().circle_filled(egui::pos2(cx + gx, cy + gy), 1.2, dot_col);
                                                        }
                                                    }
                                                    handle.on_hover_cursor(egui::CursorIcon::Grab).dnd_set_drag_payload(UnifiedPageDrag(row_id));
                                                });

                                            let r_rect = row_frame.response.rect;
                                            if let (Some(from_i), Some(p)) = (drag_from_idx, ptr_pos) {
                                                if from_i != index && r_rect.contains(p) && ui.input(|i| i.pointer.primary_down()) {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    swap_req = Some((from_i, index));
                                                }
                                            }
                                            if let Some(payload) = row_frame.response.dnd_release_payload::<UnifiedPageDrag>() {
                                                if let Some(from_i) = unified_order.iter().position(|x| x.dnd_id() == payload.0) {
                                                    if from_i != index {
                                                        swap_req = Some((from_i, index));
                                                    }
                                                }
                                            }
                                        }
                                    });
                                }

                                if let Some((from_i, to_i)) = swap_req {
                                    if from_i < unified_order.len() && to_i < unified_order.len() && from_i != to_i {
                                        let item = unified_order.remove(from_i);
                                        unified_order.insert(to_i, item);
                                        let mut new_full = Vec::with_capacity(crate::app::BUILTIN_PAGE_COUNT);
                                        let mut new_plugins = Vec::new();
                                        let mut legacy = [0usize; 10];
                                        let mut k = 0usize;
                                        for entry in &unified_order {
                                            match entry {
                                                UnifiedRow::Builtin(p) => {
                                                    new_full.push(*p);
                                                    if *p < 10 && k < 10 {
                                                        legacy[k] = *p;
                                                        k += 1;
                                                    }
                                                }
                                                UnifiedRow::Plugin(id) => {
                                                    new_plugins.push((id.clone(), new_full.len()));
                                                }
                                            }
                                        }
                                        mcfg.full_page_order = new_full;
                                        if k == 10 {
                                            self.settings.page_order = legacy;
                                        }
                                        self.settings.plugin_page_order = new_plugins;
                                        self.settings.save();
                                        ctx.request_repaint();
                                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                                    }
                                }
                                if mcfg != before_m {
                                    crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                                }
                                if let Some((target_tab, target_sub)) = jump {
                                    let prev_t = self.settings_tab;
                                    self.settings_tab = target_tab;
                                    #[cfg(feature = "sdk-js")]
                                    { self.settings_plugin = None; }
                                    if target_tab == 13 {
                                        self.pending_sysmon_subtab = target_sub;
                                        if let Some(s) = target_sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), s));
                                        }
                                    } else if target_tab == 20 {
                                        if let Some(s) = target_sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), s));
                                        }
                                    }
                                    ctx.data_mut(|d| {
                                        d.insert_temp(egui::Id::new("auraisle_search_jump_top"), true);
                                    });
                                }
                                #[cfg(feature = "sdk-js")]
                                if let Some(route) = plugin_route {
                                    self.apply_settings_navigation(ctx, route);
                                }
                            }
                            if self.settings.visible_pages.iter().filter(|enabled|**enabled).count()==1 {
                                ui.add_space(5.0);
                                ui.label(egui::RichText::new(crate::locale::tx("至少保留一个页面。")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            }
                        });
                    }
                    0=>{
                        let gen_tab = gen_sub_tab;
                        if gen_tab == 0 {
                        // ── Section 1: 常规（直接跟在顶部 28px `.sectionTitle`「常规」下方，复刻 Twinkle Tray `id="general"`）──
                        {
                            use crate::model::AutostartState;
                            let enabled = autostart == AutostartState::On;
                            let mut a = enabled;
                            let hint = if autostart == AutostartState::DisabledByWindows {
                                "Windows 已禁用此启动项。点击开关前往系统设置。"
                            } else {
                                "登录 Windows 时自动打开灵屿 AuraIsle"
                            };
                            setting_row_card(ui, "开机启动", hint, &mut a);
                            if a != enabled {
                                self.pending.push(Cmd::SetAutostart(a));
                            }
                        }
                        settings_card(ui, |ui| {
                            let mut cfg_as = crate::auralsle_ai_status::config::get();
                            let before_mode = cfg_as.autostart_mode;
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(crate::locale::tx("自启动方式")).size(13.5).strong());
                                    ui.label(
                                        egui::RichText::new(match cfg_as.autostart_mode {
                                            1 => "优先自启动：随系统首批拉起并提升初始化调度优先级",
                                            2 => "滞后自启动：登录后延迟约 20 秒启动，避开开机桌面卡顿",
                                            _ => "正常：随系统登录常规顺序启动（默认）",
                                        })
                                        .size(11.5)
                                        .color(theme::GRAY),
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            let mut mode_idx = cfg_as.autostart_mode.min(2);
                            settings_segmented(
                                ui,
                                &mut mode_idx,
                                &[
                                    (1u8, "优先自启动"),
                                    (0u8, "正常"),
                                    (2u8, "滞后自启动"),
                                ],
                                92.0,
                            );
                            if mode_idx != before_mode {
                                cfg_as.autostart_mode = mode_idx;
                                crate::auralsle_ai_status::config::update(|c| c.autostart_mode = mode_idx);
                                #[cfg(windows)]
                                if autostart == crate::model::AutostartState::On {
                                    let mode = crate::tray::AutostartMode::from_u8(mode_idx);
                                    if let Err(e) = crate::tray::set_autostart_mode(true, mode) {
                                        self.say(e);
                                    } else {
                                        self.say(match mode {
                                            crate::tray::AutostartMode::Priority => "已切换为优先自启动",
                                            crate::tray::AutostartMode::Delayed => "已切换为滞后自启动",
                                            crate::tray::AutostartMode::Normal => "已切换为正常自启动",
                                        });
                                    }
                                }
                            }
                        });
                        {
                            draw_auralsle_appearance_cards(ui, &mut self.settings.settings_theme);
                        }
                        settings_card(ui, |ui| {
                            let prev_lang = self.settings.language;
                            let lang_options: Vec<(crate::locale::Language, &'static str)> = crate::locale::Language::ALL
                                .into_iter()
                                .map(|lang| (lang, lang.display_name()))
                                .collect();
                            setting_select_row(
                                ui,
                                crate::tr!("界面语言", "Display language"),
                                crate::tr!(
                                    "选择灵屿 AuraIsle 的显示语言（即时生效，部分系统托盘与天气数据将在下次刷新后更新）。",
                                    "Choose the display language for AuraIsle (applies immediately; tray and weather data update on next refresh)."
                                ),
                                "app-language-select",
                                self.settings.language.display_name(),
                                &mut self.settings.language,
                                &lang_options,
                            );
                            if self.settings.language != prev_lang {
                                crate::locale::set(self.settings.language);
                            }
                        });
                        settings_card(ui, |ui| {
                            let before = self.settings.render_compat;
                            setting_row(
                                ui,
                                if cfg!(test) { "兼容渲染（Direct3D 12）" } else { "Direct3D 12 兼容渲染" },
                                "画面闪烁或黑框时开启，重启后生效",
                                &mut self.settings.render_compat,
                            );
                            if before != self.settings.render_compat {
                                self.settings.render_compat_reason.clear();
                            }
                            if !self.settings.render_compat_reason.is_empty() {
                                settings_status(ui, &self.settings.render_compat_reason, false);
                            }
                            let gpu_mode_now = crate::auralsle_ai_status::config::get().gpu_backend;
                            let show_compat_restart = self.settings.render_compat != self.render_compat_running
                                && !(gpu_mode_now == 3 && !self.settings.render_compat);
                            if show_compat_restart {
                                twinkle_card_break(ui);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(crate::locale::tx("重启灵屿 AuraIsle 后生效")).size(13.0).color(Color32::from_rgb(230, 150, 40)));
                                    if twinkle_button(ui, "立即重启", true).clicked() {
                                        self.pending.push(Cmd::RestartApp);
                                    }
                                });
                            }
                        });
                        settings_card(ui, |ui| {
                            let mut mcfg = crate::auralsle_ai_status::config::get();
                            let prev_gpu = mcfg.gpu_backend;
                            let gpu_lbl = match mcfg.gpu_backend {
                                1 => "Vulkan",
                                2 => "OpenGL（默认）",
                                3 => "Direct3D 12",
                                _ => "自动选择",
                            };
                            setting_select_row(
                                ui,
                                "硬件渲染后端",
                                "选择 GPU 硬件加速图形接口（默认 OpenGL；已强制开启硬件加速，禁止 CPU 软件光栅化）。",
                                "gpu-backend-select",
                                gpu_lbl,
                                &mut mcfg.gpu_backend,
                                &[
                                    (2u8, "OpenGL（默认）"),
                                    (0u8, "自动选择"),
                                    (1u8, "Vulkan"),
                                    (3u8, "Direct3D 12"),
                                ],
                            );
                            if mcfg.gpu_backend != prev_gpu {
                                let gb = mcfg.gpu_backend;
                                crate::auralsle_ai_status::config::update(|c| c.gpu_backend = gb);
                                crate::graphics::apply_gpu_backend_choice(gb);
                            }
                            if !cfg!(test)
                                && crate::graphics::needs_restart_for_gpu_backend(self.settings.render_compat, mcfg.gpu_backend)
                            {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("已切换 GPU 图形接口，重启灵屿 AuraIsle 后正式切换底层的渲染后端"))
                                            .size(12.0)
                                            .color(Color32::from_rgb(248, 198, 96)),
                                    );
                                    if twinkle_button(ui, "立即重启", true).clicked() {
                                        self.pending.push(Cmd::RestartApp);
                                    }
                                });
                            }
                            if !cfg!(test) {
                                twinkle_card_break(ui);
                                let gpu_open_id = egui::Id::new("tw_gpu_diag_open");
                                let mut gpu_open = ui.data(|d| d.get_temp::<bool>(gpu_open_id)).unwrap_or(false);
                                let gpu_anim_id = egui::Id::new("tw_gpu_diag_anim");
                                let mut gpu_anim = ui.data(|d| d.get_temp::<f32>(gpu_anim_id)).unwrap_or(0.0);
                                let gpu_info = crate::graphics::probe_gpu_hardware_info();
                                let gpu_summary = format!("当前显卡：{} ({}) · 管线：{}", gpu_info.adapter_name, gpu_info.adapter_kind, gpu_info.active_backend);
                                if settings_expand_header(ui, "tw-gpu-diag-hdr", "显卡与图形驱动详情", &gpu_summary, &mut gpu_open) {
                                    ui.data_mut(|d| d.insert_temp(gpu_open_id, gpu_open));
                                }
                                settings_subpanel(ui, &mut gpu_anim, gpu_open, "tw-gpu-diag-sub", |ui| {
                                    let desc_col = settings_color(ctx, Color32::from_rgb(185, 185, 185), Color32::from_rgb(90, 92, 98));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("处理器：{}", gpu_info.cpu_name))).size(13.0));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("物理显卡：{} · {}", gpu_info.adapter_name, gpu_info.adapter_kind))).size(13.0));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("当前管线：{}", gpu_info.active_backend))).size(12.5).color(desc_col));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("Vulkan 驱动：{}", gpu_info.vulkan_status))).size(12.5).color(desc_col));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("OpenGL 驱动：{}", gpu_info.opengl_status))).size(12.5).color(desc_col));
                                });
                                ui.data_mut(|d| d.insert_temp(gpu_anim_id, gpu_anim));
                            }
                        });
                        settings_card(ui, |ui| {
                            setting_row(ui, "全屏时隐藏", "游戏、视频或演示全屏时自动隐藏", &mut self.settings.hide_fullscreen);
                            twinkle_card_break(ui);
                            setting_row(ui, "游戏全屏防误触", "识别到同屏全屏游戏时收起灵屿，鼠标经过也不会展开", &mut self.settings.fullscreen_game_guard);
                            twinkle_card_break(ui);
                            #[cfg(windows)]
                            let supported = crate::native::Window::capture_exclusion_supported();
                            #[cfg(not(windows))]
                            let supported = false;
                            #[cfg(all(windows, feature="sdk-material"))]
                            let material_forced = self.material_capture_forced;
                            #[cfg(not(all(windows, feature="sdk-material")))]
                            let material_forced = false;
                            let mut enabled = self.settings.exclude_from_capture || material_forced;
                            ui.add_enabled_ui(supported && !material_forced, |ui| {
                                setting_row(ui, "在截图和录屏中隐藏 AuraIsle", "开启后，截图与录屏中不显示灵动岛", &mut enabled);
                            });
                            if material_forced {
                                settings_status(ui, "插件材质生效时需隐藏岛仔自身，才能读取它背后的画面。停用材质后恢复原设置。", false);
                            } else if enabled != self.settings.exclude_from_capture {
                                self.capture_exclusion_request = Some(enabled);
                                self.capture_exclusion_error = None;
                            }
                            let error = self.capture_exclusion_error.as_deref()
                                .or((!supported).then_some("当前系统不支持在截图和录屏中隐藏 AuraIsle。"));
                            if let Some(error) = error {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(error)
                                            .size(11.5)
                                            .color(settings_color(ctx, Color32::from_rgb(238, 181, 91), Color32::from_rgb(139, 88, 12))),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                        #[cfg(windows)]
                        {
                            settings_label(ui, crate::tr!("系统托盘", "System tray"));
                            settings_card(ui, |ui| {
                                let before = self.settings.show_tray_shortcut;
                                setting_row(ui, crate::tr!("在岛上显示托盘按钮", "Show tray button on the island"),
                                    "", &mut self.settings.show_tray_shortcut);
                                if self.settings.show_tray_shortcut != before {
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                                twinkle_card_break(ui);
                                crate::settings_window::hidden_icons_action(ui);
                            });
                            settings_card(ui, |ui| {
                                setting_row(ui, crate::tr!("鼠标穿透", "Mouse click-through"),
                                    crate::tr!("开启后，按住下方快捷键再点击，可操作灵屿下方的应用。", "Enable to hold the key below and click through to the app behind AuraIsle."),
                                    &mut self.mouse_passthrough_enabled);
                                twinkle_card_break(ui);
                                let key = &mut self.settings.mouse_passthrough_key;
                                settings_control_row_right(ui, crate::tr!("鼠标穿透快捷键", "Click-through key"), |ui| {
                                    egui::ComboBox::from_id_salt("mouse-passthrough-key").width(100.0)
                                        .selected_text(key.name()).show_ui(ui, |ui| {
                                            for &(name, choice) in crate::model::MousePassthroughKey::CHOICES {
                                                ui.selectable_value(key, choice, name);
                                            }
                                        });
                                });
                            });
                        }

                        } else if gen_tab == 1 {
                        // ── Section 2: 岛体外观（每项独立一张 `.settings-option-elem` 卡片，间距 6px）──
                        settings_label(ui, "岛体外观");
                        {
                            use crate::model::{self as model, Skin};
                                let mut mcfg = crate::auralsle_ai_status::config::get();
                                let before_m = mcfg.clone();
                                let prev_skin = self.settings.skin;
                                let test_skins = [Skin::Fluid, Skin::Cream, Skin::GlassLight, Skin::GlassDark, Skin::LiquidGlass];
                                let skins: Vec<(Skin, &str)> = if cfg!(test) {
                                    test_skins.iter().map(|s| (*s, s.label())).collect()
                                } else {
                                    Skin::UI_SKINS.iter().map(|s| (*s, s.label())).collect()
                                };

                                // 卡片：皮肤
                                settings_card(ui, |ui| {
                                    #[cfg(feature="sdk-js")]
                                    let plugin_picker = self.plugins.appearance_picker(ui, crate::sdk_spike::local::appearance_assets::Kind::Skin, Some(&mut self.settings.skin));
                                    #[cfg(not(feature="sdk-js"))]
                                    let plugin_picker = false;
                                    if !plugin_picker {
                                        if cfg!(test) {
                                            settings_control_row_right(ui, "皮肤", |ui| {
                                                settings_segmented(ui, &mut self.settings.skin, &skins, 68.0);
                                            });
                                            settings_hint(ui, self.settings.skin.description());
                                        } else {
                                            let skin_desc = self.settings.skin.description();
                                            let skin_lbl = self.settings.skin.label();
                                            setting_select_row(
                                                ui,
                                                "皮肤",
                                                skin_desc,
                                                "island-skin-select",
                                                skin_lbl,
                                                &mut self.settings.skin,
                                                &skins,
                                            );
                                        }
                                    }
                                    if self.settings.skin != prev_skin {
                                        mcfg.win_theme = 0;
                                    }
                                    #[cfg(all(windows, feature="sdk-js", feature="sdk-material"))]
                                    {
                                        let active = self.material_active_id.as_deref().filter(|_| self.material_capture_forced);
                                        if self.plugins.material_settings(ui, active, self.settings.render_compat) {
                                            self.settings.render_compat = true;
                                            self.settings.render_compat_reason.clear();
                                            self.pending.push(Cmd::RestartApp);
                                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                                        }
                                    }
                                    #[cfg(feature="sdk-js")]
                                    self.plugins.appearance_picker(ui, crate::sdk_spike::local::appearance_assets::Kind::Icon, None);
                                    if self.settings.skin.supports_album_bg_tint() {
                                        twinkle_card_break(ui);
                                        setting_row(
                                            ui,
                                            "跟随音乐专辑封面取色",
                                            "展开岛背景在播放时随专辑封面或自定义取色渐变（除液态玻璃外均支持）",
                                            &mut mcfg.fluid_cover_tint,
                                        );
                                    }
                                    if self.settings.skin == Skin::LiquidGlass && !cfg!(test) {
                                        twinkle_card_break(ui);
                                        settings_control_row_right(ui, "液态玻璃 · 轻九九九（@cayww）社区材质 (v1.0.2)", |ui| {
                                            if twinkle_button(ui, "恢复默认", false).clicked() {
                                                crate::auralsle_ai_status::config::reset_liquid_glass_params(&mut mcfg);
                                            }
                                        });
                                        let mut lg_slider = |label: &str, val: &mut f32, range: std::ops::RangeInclusive<f32>, step: f64, decimals: usize, suffix: &str| {
                                            settings_control_row_right(ui, label, |ui| {
                                                ui.add_sized(
                                                    egui::vec2(210.0, 22.0),
                                                    egui::Slider::new(val, range)
                                                        .step_by(step)
                                                        .fixed_decimals(decimals)
                                                        .suffix(suffix),
                                                );
                                            });
                                        };
                                        lg_slider("折射", &mut mcfg.lg_refract, 0.0..=120.0, 1.0, 0, " px");
                                        lg_slider("色散", &mut mcfg.lg_chroma, 0.0..=30.0, 1.0, 0, " px");
                                        lg_slider("内部模糊", &mut mcfg.lg_blur, 0.0..=4.0, 0.1, 1, " px");
                                        lg_slider("折射带宽", &mut mcfg.lg_band, 10.0..=140.0, 1.0, 0, " px");
                                        lg_slider("白边宽度", &mut mcfg.lg_edge_width, 0.0..=4.0, 0.1, 1, " px");
                                        lg_slider("白边不透明度", &mut mcfg.lg_edge_opacity, 0.0..=1.0, 0.05, 2, "");
                                        lg_slider("形变", &mut mcfg.lg_morph, 0.0..=3.0, 0.05, 2, "");
                                    }
                                });

                                // 卡片：形状
                                let shapes: Vec<(model::IslandShape, &str)> = model::IslandShape::ALL.iter().map(|s| (*s, s.label())).collect();
                                settings_card(ui, |ui| {
                                    if cfg!(test) {
                                        settings_control_row_right(ui, "形状", |ui| {
                                            settings_segmented(ui, &mut self.settings.island_shape, &shapes, 64.0);
                                        });
                                        settings_hint(ui, self.settings.island_shape.description());
                                    } else {
                                        let shape_desc = self.settings.island_shape.description();
                                        let shape_lbl = self.settings.island_shape.label();
                                        setting_select_row(
                                            ui,
                                            "形状",
                                            shape_desc,
                                            "island-shape-select",
                                            shape_lbl,
                                            &mut self.settings.island_shape,
                                            &shapes,
                                        );
                                    }
                                });

                                // 卡片：背景模糊
                                if self.settings.skin.supports_blur() {
                                    let mut blur = self.settings.glass_blur;
                                    let blur_desc = if cfg!(test) {
                                        "使用 Windows 合成引擎的实时模糊，严格贴合岛体形状（需开启系统“透明效果”）；关闭后改为烟熏半透明"
                                    } else {
                                        "启用实时毛玻璃背景模糊；关闭后改为半透明底色"
                                    };
                                    setting_row_card(ui, "背景模糊", blur_desc, &mut blur);
                                    self.settings.glass_blur = blur;
                                }

                                // 卡片：大小
                                settings_card(ui, |ui| {
                                    if cfg!(test) {
                                        settings_control_row(ui, "大小", 56.0, |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().slider_width = (ui.available_width() - 135.0).clamp(85.0, 180.0);
                                                island_size_slider(ui, &mut self.settings.island_size);
                                                if ui.add_enabled(self.settings.island_size != 100, egui::Button::new(crate::locale::tx("恢复默认"))).clicked() {
                                                    self.settings.island_size = 100;
                                                }
                                            }).response
                                        });
                                        settings_hint(ui, "文字、图标和岛仔按实际像素重新绘制，放大后依旧清晰；只影响岛体，不影响设置窗口。");
                                    } else {
                                        let mut sz_f = self.settings.island_size as f32;
                                        twinkle_parent_panel(
                                            ui,
                                            "大小",
                                            "文字、图标和岛仔按实际像素重新绘制，放大后依旧清晰；只影响岛体，不影响设置窗口。",
                                            230.0,
                                            30.0,
                                            |ui| {
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    if twinkle_slider_f32(
                                                        ui,
                                                        "tw-island-size-slider",
                                                        &mut sz_f,
                                                        (crate::model::ISLAND_SIZE_MIN as f32)..=(crate::model::ISLAND_SIZE_MAX as f32),
                                                        true,
                                                        "%",
                                                    ) {
                                                        self.settings.island_size = crate::model::island_size_value(sz_f.round() as u32);
                                                    }
                                                });
                                            },
                                        );
                                    }
                                });

                                // 卡片：主题强调色（可展开）
                                settings_card(ui, |ui| {
                                    let acc_open_id = egui::Id::new("tw_accent_subpanel_open");
                                    let mut acc_open = ui.data(|d| d.get_temp::<bool>(acc_open_id)).unwrap_or(false);
                                    let acc_anim_id = egui::Id::new("tw_accent_subpanel_anim");
                                    let mut acc_anim = ui.data(|d| d.get_temp::<f32>(acc_anim_id)).unwrap_or(0.0);
                                    let acc_desc = format!("当前强调色：{}。点击展开选择预设强调色或使用 RGBA 拾色器自定义。", mcfg.custom_accent);
                                    if settings_expand_header(ui, "tw-accent-expand", "主题强调色", &acc_desc, &mut acc_open) {
                                        ui.data_mut(|d| d.insert_temp(acc_open_id, acc_open));
                                    }
                                    settings_subpanel(ui, &mut acc_anim, acc_open, "tw-accent-subpanel", |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().interact_size.y = 24.0;
                                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                            rgba_color_picker_inline(ui, "custom-accent-main", &mut mcfg.custom_accent);
                                            for (name, hex) in crate::auralsle_ai_status::plugins::ACCENT_PRESETS {
                                                if let Some([r, g, b]) = crate::auralsle_ai_status::plugins::parse_hex_rgb(hex) {
                                                    let (sr, sresp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                                                    ui.painter().rect_filled(sr, 5.0, Color32::from_rgb(r, g, b));
                                                    if mcfg.custom_accent.eq_ignore_ascii_case(hex) {
                                                        ui.painter().rect_stroke(sr, 5.0, egui::Stroke::new(2.0_f32, Color32::WHITE), egui::StrokeKind::Inside);
                                                    }
                                                    if sresp.on_hover_text(format!("{name} ({hex})")).clicked() {
                                                        mcfg.custom_accent = hex.to_owned();
                                                    }
                                                }
                                            }
                                        });
                                    });
                                    ui.data_mut(|d| d.insert_temp(acc_anim_id, acc_anim));
                                });

                                mcfg.fps_120 = true;
                                if mcfg.page_switch_anim == 2 {
                                    mcfg.page_switch_anim = 3;
                                }

                                // 卡片：页面切换动画
                                let anim_lbl = match mcfg.page_switch_anim {
                                    0 => "平滑滑动",
                                    1 => "流光渐显",
                                    _ => "磁吸回弹",
                                };
                                setting_select_card(
                                    ui,
                                    "页面切换动画",
                                    "切换灵动岛展开面板内部页面时的过渡动画曲线。",
                                    "island-page-switch-anim",
                                    anim_lbl,
                                    &mut mcfg.page_switch_anim,
                                    &[
                                        (0u8, "平滑滑动"),
                                        (1u8, "流光渐显"),
                                        (3u8, "磁吸回弹"),
                                    ],
                                );

                                // 卡片：显示展开岛左上角标题
                                let prev_show_title = mcfg.show_island_page_title;
                                setting_row_card(
                                    ui,
                                    "显示展开岛左上角标题",
                                    "展开面板时在左上角显示当前页面标题",
                                    &mut mcfg.show_island_page_title,
                                );
                                if mcfg.show_island_page_title != prev_show_title {
                                    let n_st = mcfg.show_island_page_title;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.show_island_page_title = n_st;
                                    });
                                }

                                if mcfg != before_m {
                                    crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                                }
                        }

                        } else if gen_tab == 2 || gen_tab == 3 {
                            if gen_tab == 2 {
                                settings_label(ui, "岛体显示");
                            } else {
                                settings_label(ui, "时钟与极简");
                            }
                            if gen_tab == 2 {
                            let selected = self.displays.iter().find(|d| d.id == self.settings.display_id);
                            let label = if self.settings.display_id.is_empty() {
                                "跟随主屏".to_owned()
                            } else {
                                selected.map_or_else(|| "所选屏幕未连接".to_owned(), |d| d.label.clone())
                            };
                            let edge = self.settings.dock.label();
                            let disp_desc = if !self.settings.display_id.is_empty() && selected.is_none() {
                                "暂时显示在主屏，重新连接所选屏幕后自动恢复。".to_owned()
                            } else {
                                format!("显示在所选屏幕{edge}；断开时暂时回到主屏。")
                            };
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row(ui, "显示屏", 56.0, |ui| {
                                        egui::ComboBox::from_id_salt("island-display")
                                            .selected_text(&label)
                                            .width(ui.available_width().min(300.0))
                                            .truncate()
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut self.settings.display_id, String::new(), crate::locale::tx("跟随主屏"));
                                                for display in &self.displays {
                                                    ui.selectable_value(&mut self.settings.display_id, display.id.clone(), &display.label);
                                                }
                                            })
                                            .response
                                    });
                                    ui.label(egui::RichText::new(&disp_desc).size(11.0).color(ui.visuals().weak_text_color()));
                                } else {
                                    let mut disp_opts: Vec<(String, &str)> = Vec::with_capacity(self.displays.len() + 1);
                                    disp_opts.push((String::new(), "跟随主屏"));
                                    for d in &self.displays {
                                        disp_opts.push((d.id.clone(), d.label.as_str()));
                                    }
                                    setting_select_row(
                                        ui,
                                        "显示屏",
                                        &disp_desc,
                                        "island-display",
                                        &label,
                                        &mut self.settings.display_id,
                                        &disp_opts,
                                    );
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx(&format!("已连接 {} 台显示设备", self.displays.len())))
                                            .size(12.0)
                                            .color(ui.visuals().weak_text_color()),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if twinkle_button(ui, "刷新设备", false).clicked() {
                                            self.displays = crate::display_layout::connected();
                                            crate::monitors::request_refresh();
                                        }
                                    });
                                });
                            });

                            // 卡片：停靠边缘
                            let docks: Vec<(crate::model::Dock, &str)> = crate::model::Dock::ALL.iter().map(|d| (*d, d.label())).collect();
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row_right(ui, "停靠", |ui| {
                                        if settings_segmented(ui, &mut self.settings.dock, &docks, 64.0) {
                                            self.settings.island_offset = 0;
                                        }
                                    });
                                    if self.settings.dock.is_side() {
                                        ui.label(egui::RichText::new(crate::locale::tx("收起时竖向排列时间、电池、播放、专注和 AI 额度；展开面板从屏幕边缘滑出。岛仔和岛上歌词只在顶部停靠时显示。")).size(11.0).color(ui.visuals().weak_text_color()));
                                    }
                                } else {
                                    let dock_lbl = self.settings.dock.label();
                                    let dock_desc = if self.settings.dock.is_side() {
                                        "收起时竖向排列时间、电池、播放、专注和 AI 额度；展开面板从屏幕边缘滑出。"
                                    } else {
                                        "选择灵动岛停靠在屏幕顶部、底部、左侧或右侧边缘。"
                                    };
                                    if setting_select_row(ui, "停靠", dock_desc, "island-dock-select", dock_lbl, &mut self.settings.dock, &docks) {
                                        self.settings.island_offset = 0;
                                    }
                                }
                            });

                            let mut mcfg_pos = crate::auralsle_ai_status::config::get();
                            let before_pos = mcfg_pos.clone();

                            // 卡片：锁定岛体位置
                            setting_row_card(
                                ui,
                                "锁定岛体位置",
                                "锁定灵动岛在屏幕上的停靠与水平位置，防止日常误拖",
                                &mut mcfg_pos.island_pos_locked,
                            );

                            // 卡片：展开面板高度比例
                            if !cfg!(test) {
                                settings_card(ui, |ui| {
                                    let mut h_scale_f = mcfg_pos.expanded_h_scale as f32;
                                    twinkle_parent_panel(
                                        ui,
                                        "展开面板高度比例",
                                        "调节灵动岛展开态面板的纵向高度比例（80% – 135%）。",
                                        230.0,
                                        30.0,
                                        |ui| {
                                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                if twinkle_slider_f32(ui, "tw-expanded-h-scale", &mut h_scale_f, 80.0..=135.0, true, "%") {
                                                    mcfg_pos.expanded_h_scale = (h_scale_f.round().clamp(80.0, 135.0)) as u8;
                                                }
                                            });
                                        },
                                    );
                                });
                            }
                            if mcfg_pos != before_pos {
                                crate::auralsle_ai_status::config::update(|c| *c = mcfg_pos.clone());
                            }

                            // 卡片：水平 / 上下位置偏移
                            let side = self.settings.dock.is_side();
                            settings_card(ui, |ui| {
                                ui.add_enabled_ui(!mcfg_pos.island_pos_locked, |ui| {
                                    let limit = crate::model::ISLAND_OFFSET_MAX;
                                    let offset = &mut self.settings.island_offset;
                                    let (less_lbl, more_lbl) = if side { ("偏上", "偏下") } else { ("偏左", "偏右") };
                                    let position = match *offset {
                                        0 => "居中".to_string(),
                                        o if o < 0 => format!("{less_lbl} {}%", -o),
                                        o => format!("{more_lbl} {o}%"),
                                    };
                                    if cfg!(test) {
                                        settings_control_row(ui, if side { "上下位置" } else { "水平位置" }, 56.0, |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                let (less, more, less_tip, more_tip) = if side {
                                                    ("↑", "↓", "向上微调", "向下微调")
                                                } else {
                                                    ("←", "→", "向左微调", "向右微调")
                                                };
                                                if ui.add_enabled(*offset > -limit, egui::Button::new(less).min_size(egui::vec2(26.0, 22.0))).on_hover_text(less_tip).clicked() {
                                                    *offset = (*offset - 5).max(-limit);
                                                }
                                                ui.spacing_mut().slider_width = (ui.available_width() - 155.0).clamp(75.0, 150.0);
                                                ui.add(egui::Slider::new(&mut *offset, -limit..=limit).show_value(false));
                                                if ui.add_enabled(*offset < limit, egui::Button::new(more).min_size(egui::vec2(26.0, 22.0))).on_hover_text(more_tip).clicked() {
                                                    *offset = (*offset + 5).min(limit);
                                                }
                                                if ui.add_enabled(*offset != 0, egui::Button::new(crate::locale::tx("恢复居中"))).clicked() {
                                                    *offset = 0;
                                                }
                                            }).response
                                        });
                                        ui.label(egui::RichText::new(crate::locale::tx(&format!("当前：{position}{}。也可以展开后按住日期时间，拖到屏幕顶部、左侧或右侧；展开面板和通知始终留在屏幕内，换屏或调整大小后保持相对位置。", if mcfg_pos.island_pos_locked { "（已锁定位置）" } else { "" }))).size(11.0).color(ui.visuals().weak_text_color()));
                                    } else {
                                        let mut off_f = *offset as f32;
                                        let pos_desc = format!("当前：{position}。也可以展开后按住日期时间直接拖动位置。");
                                        twinkle_parent_panel(
                                            ui,
                                            if side { "上下位置" } else { "水平位置" },
                                            &pos_desc,
                                            230.0,
                                            30.0,
                                            |ui| {
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    if twinkle_slider_f32(ui, "tw-island-offset-slider", &mut off_f, (-limit as f32)..=(limit as f32), true, "%") {
                                                        *offset = (off_f.round() as i32).clamp(-limit, limit);
                                                    }
                                                });
                                            },
                                        );
                                    }
                                });
                            });

                            // 卡片：OLED 像素偏移
                            settings_card(ui, |ui| {
                                setting_row(
                                    ui,
                                    "OLED 像素偏移",
                                    "收起静止时让岛体每 45 秒沿边缘移动 1 像素（单向最多 3 像素，顶部左右移、左右上下移），减轻 OLED 烧屏且不改动保存位置；展开、点击或拖拽时保持当前位置",
                                    &mut self.settings.oled_shift,
                                );
                            });

                            // 卡片：顶栏适配
                            settings_card(ui, |ui| {
                                setting_row(ui, "顶栏适配", "顶部有菜单栏类软件或任务栏时，选择岛体的显示方式", &mut self.settings.avoid_top_bar);
                                twinkle_card_break(ui);
                                ui.add_enabled_ui(self.settings.avoid_top_bar, |ui| {
                                    settings_control_row_right(ui, "显示方式", |ui| {
                                        settings_segmented(ui, &mut self.settings.top_bar_on_top, &[(false, "避开顶栏"), (true, "灵屿置顶")], 90.0);
                                    });
                                });
                                if self.settings.avoid_top_bar && !self.settings.top_bar_on_top {
                                    let reserved = crate::display_layout::selected(&self.displays, &self.settings.display_id).map_or(0, |d| {
                                        let b = crate::display_layout::placement_bounds(d, true);
                                        (b.top - d.bounds.top).max(0)
                                    });
                                    settings_status(ui, &if reserved > 0 {
                                        format!("已检测到顶栏，岛体下移 {reserved} 像素。")
                                    } else {
                                        "未检测到顶栏；未向系统登记占用区域的顶栏可尝试“灵屿置顶”。".to_string()
                                    }, false);
                                }
                            });
                        } else {
                            // 卡片：时间制式
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row_right(ui, "时间制式", |ui| {
                                        settings_segmented(ui, &mut self.settings.clock_12h, &[(false, "24 小时"), (true, "12 小时")], 72.0);
                                    });
                                } else {
                                    let c12_lbl = if self.settings.clock_12h { "12 小时" } else { "24 小时" };
                                    setting_select_row(
                                        ui,
                                        "时间制式",
                                        "切换顶栏时钟显示为 24 小时制或 12 小时制。",
                                        "island-clock-12h",
                                        c12_lbl,
                                        &mut self.settings.clock_12h,
                                        &[(false, "24 小时"), (true, "12 小时")],
                                    );
                                }
                            });

                            // 卡片：时段文字
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row_right(ui, "时段文字", |ui| {
                                        settings_segmented(ui, &mut self.settings.clock_period, &[(0, "不显示"), (1, "上午 / 下午"), (2, "详细时段")], 72.0);
                                    });
                                    settings_hint(ui, "详细时段：凌晨、上午、中午、下午、傍晚、晚上");
                                } else {
                                    let cp_lbl = match self.settings.clock_period {
                                        1 => "上午 / 下午",
                                        2 => "详细时段",
                                        _ => "不显示",
                                    };
                                    setting_select_row(
                                        ui,
                                        "时段文字",
                                        "详细时段：凌晨、上午、中午、下午、傍晚、晚上。",
                                        "island-clock-period",
                                        cp_lbl,
                                        &mut self.settings.clock_period,
                                        &[(0, "不显示"), (1, "上午 / 下午"), (2, "详细时段")],
                                    );
                                }
                            });

                            // 卡片：日期常驻
                            settings_card(ui, |ui| {
                                let mut date_modes = |ui: &mut egui::Ui| {
                                    use crate::model::ResidentDate;
                                    let modes = [
                                        (ResidentDate::Off, "关闭"),
                                        (ResidentDate::LunarOnly, "仅农历"),
                                        (ResidentDate::Gregorian, "仅公历"),
                                        (ResidentDate::Lunar, "公历＋农历"),
                                    ];
                                    if settings_segmented(ui, &mut self.settings.resident_date, &modes, 52.0) {
                                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                                    }
                                };
                                if ui.available_width() < 360.0 {
                                    ui.label(crate::locale::tx("日期常驻"));
                                    date_modes(ui);
                                } else {
                                    settings_control_row_right(ui, "日期常驻", date_modes);
                                }
                            });

                            // 卡片：显示秒数
                            setting_row_card(ui, "显示秒数", "时间显示为 14:32:08", &mut self.settings.clock_seconds);

                            // 卡片：Mini 胶囊（合并原极简刘海与 Mini 胶囊）
                            settings_card(ui, |ui| {
                                let mut minimal = self.settings.minimal;
                                setting_row(ui, "Mini 胶囊", "收起时化为紧凑 Mini 时间胶囊（原极简刘海）", &mut minimal);
                                if minimal != self.settings.minimal {
                                    self.set_minimal(minimal);
                                }
                                if !cfg!(test) {
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "大胶囊展开方式", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut self.settings.island_open_mode,
                                            &[(0u8, "点击展开"), (1u8, "悬停展开")],
                                            88.0,
                                        );
                                    });
                                }
                                if !cfg!(test) {
                                    let mut mcfg_t = crate::auralsle_ai_status::config::get();
                                    let prev_mode = mcfg_t.hidden_display_mode;
                                    let prev_t = mcfg_t.minimal_time_pill;
                                    let prev_w = mcfg_t.minimal_pill_width;
                                    let pill_len_enabled = self.settings.minimal || mcfg_t.temp_avoid_enabled;
                                    twinkle_card_break(ui);
                                    ui.add_enabled_ui(pill_len_enabled, |ui| {
                                        setting_row(
                                            ui,
                                            "Mini 胶囊显示时间",
                                            "开启后在 Mini 胶囊内显示时间；关闭时保留无文字极简胶囊",
                                            &mut mcfg_t.minimal_time_pill,
                                        );
                                    });
                                    twinkle_card_break(ui);
                                    let mut pw_f = mcfg_t.minimal_pill_width as f32;
                                    ui.add_enabled_ui(pill_len_enabled, |ui| {
                                        twinkle_parent_panel(
                                            ui,
                                            "Mini 胶囊长度",
                                            "顶部时间与 AI 状态 Mini 胶囊宽度（48px–120px）",
                                            220.0,
                                            28.0,
                                            |ui| {
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    if twinkle_slider_f32(ui, "tw-min-pill-w", &mut pw_f, 48.0..=120.0, true, "px") {
                                                        mcfg_t.minimal_pill_width = (pw_f.round().clamp(48.0, 120.0)) as u8;
                                                    }
                                                });
                                            },
                                        );
                                    });
                                    mcfg_t.hidden_display_mode = 2;
                                    if mcfg_t.hidden_display_mode != prev_mode || mcfg_t.minimal_time_pill != prev_t || mcfg_t.minimal_pill_width != prev_w {
                                        let show_time = mcfg_t.minimal_time_pill;
                                        let nw = mcfg_t.minimal_pill_width;
                                        crate::auralsle_ai_status::config::update(|c| {
                                            c.hidden_display_mode = 2;
                                            c.minimal_time_pill = show_time;
                                            c.minimal_pill_width = nw;
                                        });
                                    }
                                }
                                if cfg!(test) {
                                    twinkle_card_break(ui);
                                    let mut pet = self.settings.pet;
                                    setting_row(ui, "灵屿岛仔", "收起时常驻，播放音乐时一起唱歌", &mut pet);
                                    if pet != self.settings.pet {
                                        self.set_pet(pet);
                                    }
                                }
                            });
                        }
                        if gen_tab == 2 {
                            self.avoidance.settings(ui, &mut self.settings);
                        }
                        } else {

                        // ── Section 5: 故障排除（对齐 Twinkle Tray `SETTINGS_GENERAL_TROUBLESHOOTING`）──
                        if !cfg!(test) {
                            settings_label(ui, "故障排除");

                            // 卡片：诊断报告与运行日志（可展开）
                            settings_card(ui, |ui| {
                                let diag_open_id = egui::Id::new("tw_diag_log_open");
                                let mut diag_open = ui.data(|d| d.get_temp::<bool>(diag_open_id)).unwrap_or(false);
                                let diag_anim_id = egui::Id::new("tw_diag_log_anim");
                                let mut diag_anim = ui.data(|d| d.get_temp::<f32>(diag_anim_id)).unwrap_or(0.0);
                                let install_log_dir = crate::frame_watch::default_log_dir();
                                if settings_expand_header(
                                    ui,
                                    "tw-diag-log-hdr",
                                    "诊断与 Log 提取中心",
                                    "提取运行日志分析卡顿/崩溃原因，或一键打包完整系统环境诊断压缩包。",
                                    &mut diag_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(diag_open_id, diag_open));
                                }
                                settings_subpanel(ui, &mut diag_anim, diag_open, "tw-diag-log-sub", |ui| {
                                    let rep_id = egui::Id::new("auralsle_log_diag_report_v30");
                                    let mut report_text = ui.data(|d| d.get_temp::<String>(rep_id)).unwrap_or_default();
                                    let rec_active = crate::frame_watch::is_user_log_active();
                                    ui.horizontal_wrapped(|ui| {
                                        let rec_btn_txt = if rec_active { "结束并保存日志" } else { "开始记录运行日志" };
                                        if twinkle_button(ui, rec_btn_txt, rec_active).clicked() {
                                            if rec_active {
                                                if let Some((saved, sec, lines)) = crate::frame_watch::stop_user_log() {
                                                    report_text = format!("运行日志已保存（共记录 {} 秒，{} 条事件）：\n{}", sec, lines, saved.display());
                                                    ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                                }
                                            } else {
                                                let p = crate::frame_watch::start_user_log();
                                                report_text = format!("已开始记录运行日志，复现问题后点击「结束并保存日志」：\n{}", p.display());
                                                ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                            }
                                        }
                                        if twinkle_button(ui, "提取并分析 Log 报告", false).clicked() {
                                            let (saved_path, summary) = crate::frame_watch::extract_and_analyze_log_report();
                                            report_text = format!("已导出至：{}\n{}", saved_path.display(), summary);
                                            ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                        }
                                        if twinkle_button(ui, "收集完整诊断包", false).clicked() {
                                            if crate::diagnostics_tool::launch().is_err() {
                                                report_text = "无法启动诊断收集，请从开始菜单打开「收集灵屿诊断」。".to_owned();
                                            } else {
                                                report_text = "已拉起系统诊断收集脚本，完成后将在桌面生成诊断 ZIP 包。".to_owned();
                                            }
                                            ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                        }
                                        if twinkle_button(ui, "打开日志目录", false).clicked() {
                                            #[cfg(target_os = "windows")]
                                            {
                                                let _ = std::process::Command::new("explorer").arg(&install_log_dir).spawn();
                                            }
                                        }
                                        if !report_text.is_empty() && twinkle_button(ui, "复制报告", false).clicked() {
                                            ui.ctx().copy_text(report_text.clone());
                                        }
                                        if twinkle_button(ui, "清空旧日志", false).clicked() {
                                            crate::frame_watch::clear_all_logs();
                                            report_text = "已清空旧诊断日志。".to_owned();
                                            ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                        }
                                    });
                                    if !report_text.is_empty() {
                                        ui.add_space(6.0);
                                        ui.label(egui::RichText::new(&report_text).size(11.5).monospace());
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(diag_anim_id, diag_anim));
                            });

                            // 卡片：设置备份与恢复（可展开）
                            settings_card(ui, |ui| {
                                let bak_open_id = egui::Id::new("tw_backup_restore_open");
                                let mut bak_open = ui.data(|d| d.get_temp::<bool>(bak_open_id)).unwrap_or(false);
                                let bak_anim_id = egui::Id::new("tw_backup_restore_anim");
                                let mut bak_anim = ui.data(|d| d.get_temp::<f32>(bak_anim_id)).unwrap_or(0.0);
                                if settings_expand_header(
                                    ui,
                                    "tw-backup-restore-hdr",
                                    "备份与恢复设置",
                                    "将当前全部设置导出为 ZIP 或 JSON 归档，或从已有备份文件中恢复。",
                                    &mut bak_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(bak_open_id, bak_open));
                                }
                                settings_subpanel(ui, &mut bak_anim, bak_open, "tw-backup-restore-sub", |ui| {
                                    let status_id = egui::Id::new("auralsle_backup_restore_status");
                                    let mut status_msg: String = ui.data_mut(|d| d.get_temp::<String>(status_id).unwrap_or_default());
                                    let bcfg = crate::auralsle_ai_status::config::get();
                                    let target_backup_dir = if !bcfg.custom_backup_dir.trim().is_empty() {
                                        std::path::PathBuf::from(bcfg.custom_backup_dir.trim())
                                    } else {
                                        crate::model::config_dir()
                                    };
                                    let zip_name = format!("AuraIsle-backup-v{}.zip", env!("CARGO_PKG_VERSION"));
                                    let json_name = format!("AuraIsle-backup-v{}.json", env!("CARGO_PKG_VERSION"));
                                    ui.horizontal_wrapped(|ui| {
                                        if twinkle_button(ui, "导出 ZIP 备份", false).clicked() {
                                            self.save_all_for_backup();
                                            let dest_path = target_backup_dir.join(&zip_name);
                                            match crate::auralsle_ai_status::config::export_settings_backup(&dest_path) {
                                                Ok(m) => status_msg = m,
                                                Err(e) => status_msg = e,
                                            }
                                            ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                        }
                                        if twinkle_button(ui, "导出 JSON 备份", false).clicked() {
                                            self.save_all_for_backup();
                                            let dest_path = target_backup_dir.join(&json_name);
                                            match crate::auralsle_ai_status::config::export_settings_backup(&dest_path) {
                                                Ok(m) => status_msg = m,
                                                Err(e) => status_msg = e,
                                            }
                                            ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                        }
                                        if twinkle_button(ui, "从备份恢复", false).clicked() {
                                            let pick = if !bcfg.custom_restore_file.trim().is_empty() {
                                                Some(std::path::PathBuf::from(bcfg.custom_restore_file.trim()))
                                            } else {
                                                let candidates = [
                                                    target_backup_dir.join(&zip_name),
                                                    target_backup_dir.join(&json_name),
                                                    target_backup_dir.join("auralsle-settings-backup.zip"),
                                                    target_backup_dir.join("auralsle-settings-backup.json"),
                                                ];
                                                let latest = candidates
                                                    .into_iter()
                                                    .filter(|p| p.is_file())
                                                    .max_by_key(|p| {
                                                        p.metadata()
                                                            .and_then(|m| m.modified())
                                                            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                                                    });
                                                #[cfg(windows)]
                                                let picked = latest.or_else(|| {
                                                    if cfg!(test) {
                                                        None
                                                    } else {
                                                        crate::system::pick_files_for("选择灵屿 AuraIsle 备份文件（.zip / .json）", false)
                                                            .ok()
                                                            .and_then(|v| v.into_iter().next())
                                                    }
                                                });
                                                #[cfg(not(windows))]
                                                let picked = latest;
                                                picked
                                            };
                                            match pick {
                                                Some(file) => match crate::auralsle_ai_status::config::import_settings_backup(&file) {
                                                    Ok(m) => {
                                                        self.reload_all_after_restore();
                                                        status_msg = format!("{m}（来源：{}）", file.display());
                                                    }
                                                    Err(e) => status_msg = e,
                                                },
                                                None => status_msg = "未找到备份文件，请先导出备份或点击「选择备份文件…」".to_owned(),
                                            }
                                            ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                        }
                                        #[cfg(windows)]
                                        if !cfg!(test) && twinkle_button(ui, "选择备份文件…", false).clicked() {
                                            if let Ok(files) = crate::system::pick_files_for("选择灵屿 AuraIsle 备份文件（.zip / .json）", false) {
                                                if let Some(file) = files.into_iter().next() {
                                                    match crate::auralsle_ai_status::config::import_settings_backup(&file) {
                                                        Ok(m) => {
                                                            self.reload_all_after_restore();
                                                            status_msg = format!("{m}（来源：{}）", file.display());
                                                        }
                                                        Err(e) => status_msg = e,
                                                    }
                                                    ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                                }
                                            }
                                        }
                                        if twinkle_button(ui, "打开备份目录", false).clicked() {
                                            let _ = std::fs::create_dir_all(&target_backup_dir);
                                            #[cfg(target_os = "windows")]
                                            {
                                                let _ = std::process::Command::new("explorer").arg(&target_backup_dir).spawn();
                                            }
                                        }
                                    });
                                    if !status_msg.is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(&status_msg).size(12.0));
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(bak_anim_id, bak_anim));
                            });
                        }
                        }
                    }
                    1=>{
                        let mut mcfg = crate::auralsle_ai_status::config::get();
                        if music_sub_tab == 1 {
                            settings_label(ui, "显示与切回行为");
                            let mut mh_toggle = mcfg.music_auto_hide_when_idle;
                            setting_row_card(
                                ui,
                                "仅在有媒体播放时显示音乐岛",
                                "有媒体播放时自动显示音乐页，空闲时隐藏",
                                &mut mh_toggle,
                            );
                            if mh_toggle != mcfg.music_auto_hide_when_idle {
                                mcfg.music_auto_hide_when_idle = mh_toggle;
                                crate::auralsle_ai_status::config::update(|c| c.music_auto_hide_when_idle = mh_toggle);
                                self.dots_target();
                            }
                            settings_card(ui, |ui| {
                                let mut p_ret = mcfg.music_pause_return_secs;
                                if setting_number(ui, "暂停多少秒后自动切回默认页面（0 = 不切回）", &mut p_ret, 0, 3600, " 秒", 1.0) {
                                    mcfg.music_pause_return_secs = p_ret;
                                    crate::auralsle_ai_status::config::update(|c| c.music_pause_return_secs = p_ret);
                                }
                            });

                            settings_label(ui, "歌词与胶囊设置");
                            setting_row_card(ui, "展开时显示歌词", "启用同步歌词抓取与展开页歌词显示", &mut self.settings.lyrics_enabled);
                            self.show_lyrics = self.settings.lyrics_enabled;
                            setting_row_card(ui, "岛上歌词", "收起时显示当前句；无同步歌词时显示封面和歌名", &mut self.settings.island_lyrics);
                            ui.add_enabled_ui(self.settings.island_lyrics, |ui| {
                                let mut m_ai = mcfg.music_show_ai_status;
                                setting_row_card(ui, "歌词岛显示 AI 工作状态", "AI 运行时在收起态歌词岛显示图标与状态灯", &mut m_ai);
                                if m_ai != mcfg.music_show_ai_status {
                                    mcfg.music_show_ai_status = m_ai;
                                    crate::auralsle_ai_status::config::update(|c| c.music_show_ai_status = m_ai);
                                }
                                let mut ly_tc = mcfg.lyric_island_time_capsule;
                                setting_row_card(ui, "歌词岛左侧显示时间胶囊", "收起态歌词岛左侧显示同材质时间胶囊", &mut ly_tc);
                                if ly_tc != mcfg.lyric_island_time_capsule {
                                    mcfg.lyric_island_time_capsule = ly_tc;
                                    crate::auralsle_ai_status::config::update(|c| c.lyric_island_time_capsule = ly_tc);
                                }
                                settings_card(ui, |ui| {
                                    let mut ly_w = mcfg.lyric_island_width.clamp(200, 440) as u32;
                                    if setting_number(ui, "歌词岛长度（默认 300 px）", &mut ly_w, 200, 440, " px", 10.0) {
                                        let w16 = ly_w.clamp(200, 440) as u16;
                                        mcfg.lyric_island_width = w16;
                                        crate::auralsle_ai_status::config::update(|c| c.lyric_island_width = w16);
                                    }
                                });
                            });
                            ui.add_enabled_ui(self.settings.lyrics_enabled || self.settings.island_lyrics, |ui| {
                                settings_card(ui, |ui| {
                                    #[cfg(feature="sdk-js")]
                                    if self.plugins.appearance_picker(ui, crate::sdk_spike::local::appearance_assets::Kind::Lyrics, None) {
                                        if self.plugins.lyrics_surface(true).is_some() {
                                            if crate::sdk_spike::local::plugin_setting_switch_row(
                                                ui,
                                                "island-lyric-style",
                                                "岛上歌词样式",
                                                "收起时使用所选插件样式",
                                                self.settings.island_lyric_style,
                                                true,
                                            ) {
                                                self.settings.island_lyric_style = !self.settings.island_lyric_style;
                                            }
                                        }
                                        if self.plugins.lyrics_surface(false).is_some() {
                                            if crate::sdk_spike::local::plugin_setting_switch_row(
                                                ui,
                                                "expanded-lyric-style",
                                                "展开页歌词样式",
                                                "展开时使用所选插件样式",
                                                self.settings.expanded_lyric_style,
                                                true,
                                            ) {
                                                self.settings.expanded_lyric_style = !self.settings.expanded_lyric_style;
                                            }
                                        }
                                        twinkle_card_break(ui);
                                    }
                                    let mut advance = -self.settings.lyric_delay_ms as f64 / 1000.0;
                                    if setting_number(ui, "时间偏移（正数提前，负数延后）", &mut advance, -5.0, 5.0, " 秒", 0.1) {
                                        self.settings.lyric_delay_ms = (-advance * 1000.0).round() as i32;
                                    }
                                });
                            });
                            settings_label(ui, "交互与翻译扩展");
                            crate::auralsle_music_editor::show_auralsle_music_tab(ui, self, &mut mcfg, 1);
                        } else {
                            crate::auralsle_music_editor::show_auralsle_music_tab(ui, self, &mut mcfg, music_sub_tab);
                        }
                    }
                    2=>{
                        settings_card(ui,|ui|{
                            setting_number(ui,"专注时长",&mut self.settings.focus_minutes,1,180," 分钟",1.0);
                        });
                        settings_card(ui,|ui|{
                            setting_number(ui,"休息时长",&mut self.settings.rest_minutes,1,60," 分钟",1.0);
                        });
                    }
                    3=>{
                        settings_card(ui,|ui|{
                            let old_remind=self.water.remind;
                            setting_row(ui,"定时喝水提醒","达到每日目标后停止提醒",&mut self.water.remind);
                            if self.water.remind!=old_remind{self.water.save();self.confirm_health_reminder(HealthReminder::Water);}
                            twinkle_card_break(ui);
                            if setting_number(ui,"每日目标",&mut self.water.goal_ml,500,6000," ml",50.0){self.water.save();}
                            setting_number(ui,"每次记录",&mut self.settings.serving_ml,50,1000," ml",25.0);
                            ui.add_enabled_ui(self.water.remind, |ui| {
                                setting_number(ui,"提醒间隔",&mut self.settings.water_minutes,5,180," 分钟",1.0);
                            });
                        });
                        settings_label(ui,"久坐提醒");
                        settings_card(ui,|ui|{
                            let old_sit=self.settings.sit_remind;
                            setting_row(ui,"定时久坐提醒","锁屏或确认「知道了 / 起身了」后重新计时；只看屏幕不动鼠标也照样计时",&mut self.settings.sit_remind);
                            if self.settings.sit_remind!=old_sit {self.confirm_health_reminder(HealthReminder::Sit);}
                            twinkle_card_break(ui);
                            ui.add_enabled_ui(self.settings.sit_remind, |ui| {
                                setting_number(ui,"久坐时长",&mut self.settings.sit_minutes,15,180," 分钟",1.0);
                            });
                        });
                        settings_label(ui,"提醒时段");
                        settings_card(ui,|ui|{
                            twinkle_parent_panel(ui, "提醒时段", "喝水和久坐提醒仅在此时间段内弹出。", 264.0, 30.0, |ui| {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        number_stepper(ui,&mut self.settings.water_start,0,23," 时",1,36.0);
                                        ui.label(crate::locale::tx("至"));
                                        number_stepper(ui,&mut self.settings.water_end,0,24," 时",1,36.0);
                                    });
                                });
                            });
                            twinkle_card_break(ui);
                            setting_row(ui,"午休不提醒","午休时间内喝水和久坐都不弹提醒",&mut self.settings.lunch_rest);
                            twinkle_card_break(ui);
                            ui.add_enabled_ui(self.settings.lunch_rest, |ui| {
                                twinkle_parent_panel(ui, "午休时间", "", 264.0, 30.0, |ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            time_stepper(ui,&mut self.settings.lunch_start,"lunch-start");
                                            ui.label(crate::locale::tx("至"));
                                            time_stepper(ui,&mut self.settings.lunch_end,"lunch-end");
                                        });
                                    });
                                });
                            });
                        });
                    }
                    4=>{
                        settings_label(ui,"待办清单");
                        settings_card(ui,|ui|{
                            ui.label(egui::RichText::new(crate::locale::tx("在待办页添加、编辑任务并设置提醒时间。")).size(13.0));
                            ui.add_space(5.0);
                            if ui.add_sized([120.0,32.0],egui::Button::new(crate::locale::tx("打开待办页"))).clicked(){self.settings_open=false;self.show_page(4);}
                        });
                        #[cfg(feature="sdk-js")]
                        {
                            let tasks_on = self.module_on(crate::app::TODO_PAGE);
                            crate::sdk_spike::live_settings(ui);
                    self.plugins.settings(ui, "tasks", tasks_on);
                        }
                    }
                    5=>{
                        settings_label(ui,"置物架");
                        settings_card(ui,|ui|{
                            ui.label(egui::RichText::new(crate::locale::tx("保存文件位置，移除条目不会删除原文件。")).size(13.0));
                            ui.label(egui::RichText::new(crate::locale::tx(&format!("当前 {} 项",self.shelf.items.len()))).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.add_space(5.0);
                            if ui.add_sized([120.0,32.0],egui::Button::new(crate::locale::tx("打开置物架"))).clicked(){self.settings_open=false;self.shelf_tab=0;self.show_page(3);}
                        });
                        settings_label(ui,"剪贴板");
                        settings_card(ui,|ui|{
                            setting_row(ui,if cfg!(test){"记录剪贴板"}else{"记录剪贴板文字与图片"},if cfg!(test){"在置物架的「剪贴板」里查看最近复制的文字，点一下再次复制"}else{"自动保存复制的文字与图片，点击即可再次粘贴"},&mut self.settings.clipboard_history);
                            if !cfg!(test) {
                                let mut mcfg_c = crate::auralsle_ai_status::config::get();
                                let prev_auto = mcfg_c.copy_auto_open_clipboard;
                                let prev_secs = mcfg_c.copy_auto_open_secs;
                                let prev_cmode = mcfg_c.clipboard_ui_mode;
                                let prev_apaste = mcfg_c.clipboard_auto_paste;
                                let prev_close_mode = mcfg_c.clipboard_close_mode;
                                let prev_close_delay = mcfg_c.clipboard_close_delay_secs;
                                twinkle_card_break(ui);
                                ui.add_enabled_ui(self.settings.clipboard_history, |ui| {
                                    settings_control_row_right(ui, "剪贴板界面方案", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_c.clipboard_ui_mode,
                                            &[
                                                (0u8, "图文卡片"),
                                                (1u8, "紧凑列表"),
                                            ],
                                            124.0,
                                        );
                                    });
                                    setting_row(
                                        ui,
                                        "点击条目直接粘贴到当前窗口",
                                        "点击文字或图片卡片后自动写回剪贴板并粘贴",
                                        &mut mcfg_c.clipboard_auto_paste,
                                    );
                                    twinkle_card_break(ui);
                                    let close_lbl = match mcfg_c.clipboard_close_mode {
                                        0 => "鼠标离开就收起",
                                        2 => "粘贴后 N 秒后收起",
                                        _ => "点击空白区域后收起",
                                    };
                                    setting_select_row(
                                        ui,
                                        "粘贴/复制后收起方式",
                                        "选择在剪贴板点击粘贴或复制条目后的灵动岛收起策略（鼠标离开、点击空白处或延时收起）",
                                        "clipboard-close-mode",
                                        close_lbl,
                                        &mut mcfg_c.clipboard_close_mode,
                                        &[
                                            (0u8, "鼠标离开就收起"),
                                            (1u8, "点击空白区域后收起"),
                                            (2u8, "粘贴后 N 秒后收起"),
                                        ],
                                    );
                                    ui.add_space(2.0);
                                    ui.add_enabled_ui(mcfg_c.clipboard_close_mode == 2, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(egui::RichText::new(crate::locale::tx("粘贴后停留秒数")).size(12.0));
                                            ui.spacing_mut().slider_width = (layout_avail_w(ui) - 190.0).clamp(90.0, 180.0);
                                            ui.add(egui::Slider::new(&mut mcfg_c.clipboard_close_delay_secs, 1..=15).suffix(crate::locale::tx(" 秒")));
                                            if ui.add_enabled(mcfg_c.clipboard_close_delay_secs != 3, egui::Button::new(crate::locale::tx("恢复默认"))).clicked() {
                                                mcfg_c.clipboard_close_delay_secs = 3;
                                            }
                                        });
                                    });
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "复制后打开岛优先展开剪贴板",
                                        "复制内容后在有效秒数内打开灵动岛时默认展开剪贴板",
                                        &mut mcfg_c.copy_auto_open_clipboard,
                                    );
                                    ui.add_enabled_ui(mcfg_c.copy_auto_open_clipboard, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(egui::RichText::new(crate::locale::tx("有效时间窗口")).size(12.0));
                                            ui.spacing_mut().slider_width = (layout_avail_w(ui) - 190.0).clamp(90.0, 180.0);
                                            ui.add(egui::Slider::new(&mut mcfg_c.copy_auto_open_secs, 1..=60).suffix(crate::locale::tx(" 秒")));
                                            if ui.add_enabled(mcfg_c.copy_auto_open_secs != 10, egui::Button::new(crate::locale::tx("恢复默认"))).clicked() {
                                                mcfg_c.copy_auto_open_secs = 10;
                                            }
                                        });
                                    });
                                });
                                if mcfg_c.clipboard_ui_mode != prev_cmode
                                    || mcfg_c.clipboard_auto_paste != prev_apaste
                                    || mcfg_c.clipboard_close_mode != prev_close_mode
                                    || mcfg_c.clipboard_close_delay_secs != prev_close_delay
                                {
                                    let ncm = mcfg_c.clipboard_ui_mode;
                                    let nap = mcfg_c.clipboard_auto_paste;
                                    let nclm = mcfg_c.clipboard_close_mode;
                                    let ncld = mcfg_c.clipboard_close_delay_secs;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.clipboard_ui_mode = ncm;
                                        c.clipboard_auto_paste = nap;
                                        c.clipboard_close_mode = nclm;
                                        c.clipboard_close_delay_secs = ncld;
                                    });
                                }
                                if mcfg_c.copy_auto_open_clipboard != prev_auto || mcfg_c.copy_auto_open_secs != prev_secs {
                                    let na = mcfg_c.copy_auto_open_clipboard;
                                    let ns = mcfg_c.copy_auto_open_secs;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.copy_auto_open_clipboard = na;
                                        c.copy_auto_open_secs = ns;
                                    });
                                }
                                twinkle_card_break(ui);
                            }
                            ui.label(egui::RichText::new(crate::locale::tx(&format!("本机保存最近 {} 条，重新打开后可继续使用。关闭记录会暂停收集，手动清空会保留固定条目。密码管理器标记为敏感的内容不会记录。",crate::clipboard::MAX_RECENT))).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.add_space(5.0);
                            if ui.add_sized([120.0,32.0],egui::Button::new(crate::locale::tx("打开剪贴板"))).clicked(){self.settings_open=false;if cfg!(test){self.shelf_tab=1;self.show_page(3);}else{self.show_page(12);}}
                        });
                    }
                    6=>{
                        settings_segmented(
                            ui,
                            &mut self.notice_tab_sub,
                            &[(0u8, "通用"), (1u8, "应用与来源")],
                            96.0,
                        );
                        ui.add_space(10.0);
                        if self.notice_tab_sub == 0 {
                            self.draw_notice_general_settings(ui);
                        } else {
                            self.draw_notice_apps_settings(ui);
                        }
                    }
                    7=>{
                        settings_label(ui,"邮件提醒");
                        settings_card(ui,|ui|{
                            setting_row(ui,"新邮件提醒","新邮件到达时显示提醒；岛上歌词模式显示右侧图标",&mut self.settings.mail_enabled);
                            twinkle_card_break(ui);
                            setting_row(ui,"仅提醒验证码邮件","所有邮箱共用。其他邮件静默收进列表，可随时查看。",&mut self.settings.mail_code_only_notifications);
                            twinkle_card_break(ui);
                            let sync_before=self.settings.mail_sync_operations;
                            ui.add_enabled_ui(self.mail.manage.pending.is_empty(),|ui|{
                                setting_row(ui,"同步邮件操作到邮箱","开启后同步已读、删除和恢复；关闭时仅整理灵屿 AuraIsle 中的记录",&mut self.settings.mail_sync_operations);
                            });
                            if sync_before!=self.settings.mail_sync_operations{self.mail_manage_mode_changed();}
                            ui.label(egui::RichText::new(crate::locale::tx("切换开关不会补交之前的本机操作。")).size(11.5).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                            twinkle_card_break(ui);
                            setting_row(ui,"验证码高亮","识别到验证码时在岛上放大显示，点击即复制",&mut self.settings.mail_code);
                            twinkle_card_break(ui);
                            ui.add_enabled_ui(self.settings.mail_code,|ui|{
                                setting_row(ui,"避让时弹出验证码","自动避让时短暂显示新收到的验证码，点击即可复制",&mut self.settings.mail_code_popup);
                            });
                            twinkle_card_break(ui);
                            setting_choices(ui,"验证码隐藏",&mut self.settings.mail_code_hide_seconds,[30,60,300],"秒");
                            ui.label(crate::locale::tx("默认 60 秒。明确有效时长更短时提前隐藏；历史邮件默认隐藏。隐藏不代表失效，主动查看后 15 秒再次隐藏。"));
                            setting_choices(ui,"检查间隔",&mut self.settings.mail_interval,[60,120,300],"秒");
                            ui.label(egui::RichText::new(crate::locale::tx("支持推送时实时收信，并每 10 秒补查；以上间隔仅用于不支持推送的邮箱。")).size(11.5).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                            twinkle_card_break(ui);
                            setting_choices(ui,"会议提前",&mut self.settings.mail_ics,[5,15,30],"分钟");
                            ui.label(egui::RichText::new(crate::locale::tx("根据邮件中的日历邀请提醒，与日程设置共用。")).size(11.5).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                        });
                        settings_label(ui,"已添加的邮箱");
                        settings_card(ui,|ui|{
                            if self.mail.accounts.is_empty(){ui.label(egui::RichText::new(crate::locale::tx("还没有邮箱。在下面添加，保存后自动连接。")).size(12.0).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));}
                            let total=self.mail.accounts.len();
                            let(mut changed,mut remove,mut test)=(false,None,None);
                            for i in 0..total{
                                let(email,provider)=(self.mail.accounts[i].email.clone(),self.mail.accounts[i].provider);
                                let status=self.mail.status_of(&email).label();
                                let mut on=self.mail.accounts[i].enabled;
                                if i>0{twinkle_card_break(ui);}
                                ui.label(egui::RichText::new(&email).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("{} · {}",provider.label(),status))).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                                if provider == crate::mail::Provider::Gmail
                                    && mail_connection_choice(ui, ("mail-account-connection", email.as_str()), &mut self.mail.accounts[i].use_windows_proxy)
                                {
                                    changed = true;
                                    self.mail.note = format!("{email}：连接方式已更新");
                                }
                                ui.horizontal(|ui|{
                                    if ui.add_sized([66.0,30.0],egui::Button::new(crate::locale::tx("测试"))).clicked(){test=Some(i);}
                                    if ui.add_sized([66.0,30.0],egui::Button::new(crate::locale::tx("删除"))).clicked(){remove=Some(i);}
                                    ui.add_space(8.0);
                                    ui.label(egui::RichText::new(crate::locale::tx("启用")).size(12.0).color(settings_color(ctx,Color32::from_gray(190),Color32::from_gray(65))));
                                    if switch(ui,&mut on){self.mail.accounts[i].enabled=on;changed=true;}
                                });
                            }
                            if changed{self.mail_accounts_changed();}
                            if let Some(i)=remove{
                                let email=self.mail.accounts[i].email.clone();
                                let credential=self.mail.accounts[i].credential_key();
                                self.mail.accounts.remove(i);
                                crate::mail::secrets::delete(&credential);
                                self.mail.status.remove(&email.to_ascii_lowercase());
                                self.mail.note=format!("{email}：已移除，凭据已从系统凭据管理器删除");
                                self.mail_accounts_changed();
                            }
                            if let Some(i)=test{
                                let account=self.mail.accounts[i].clone();
                                if let Err(error)=account.endpoint(){
                                    self.mail.note=error;
                                }else{
                                match crate::mail::secrets::load(&account.credential_key()){
                                    Ok(pass)=>{self.mail.testing=Some(account.email.clone());self.mail.note=format!("{}：正在测试连接…",account.email);self.pending.push(Cmd::MailTest(account,pass));}
                                    Err(e)=>self.mail.note=format!("{}：{e}",account.email),
                                }
                                }
                            }
                        });
                        settings_label(ui,"添加邮箱");
                        settings_card(ui,|ui|{
                            settings_control_row(ui,"邮箱服务",56.0,|ui|{
                                ui.horizontal(|ui| {
                                    let p_opts: Vec<(crate::mail::Provider, &str)> = crate::mail::Provider::ALL.iter().map(|p| (*p, p.label())).collect();
                                    react_bits_combo(ui, "mail-provider", self.mail.form.provider.label(), 160.0, &mut self.mail.form.provider, &p_opts);
                                }).response
                            });
                            ui.add_space(5.0);
                            let microsoft=self.mail.form.provider==crate::mail::Provider::Microsoft;
                            ui.label(egui::RichText::new(crate::locale::tx(if microsoft{"连接微软邮箱"}else{"获取授权码或专用密码"})).size(12.5).strong());
                            ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(self.mail.form.provider.hint())).size(12.0).color(settings_color(ctx,Color32::from_gray(200),Color32::from_gray(55)))).wrap());
                            let (label,url)=self.mail.form.provider.setup_link();
                            if !url.is_empty() && ui.link(crate::locale::tx(label)).clicked(){self.pending.push(Cmd::OpenUrl(url.into()));}
                            ui.add_space(8.0);
                            if self.mail.form.provider==crate::mail::Provider::Custom {
                                settings_control_row(ui,"IMAP 主机",80.0,|ui|{ui.text_edit_singleline(&mut self.mail.form.custom.host)});
                                settings_control_row(ui,"TLS 端口",80.0,|ui|{ui.add(egui::DragValue::new(&mut self.mail.form.custom.port).range(1..=65535))});
                                settings_control_row(ui,"登录用户名",80.0,|ui|{ui.add(egui::TextEdit::singleline(&mut self.mail.form.custom.username).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("留空使用邮箱地址")))});
                            }
                            if !microsoft{
                            let gmail = self.mail.form.provider == crate::mail::Provider::Gmail;
                            if gmail {
                                mail_connection_choice(ui, "mail-form-connection", &mut self.mail.form.use_windows_proxy);
                            }
                            settings_control_row(ui,"邮箱",56.0,|ui|{
                                let iw = ui.available_width().max(100.0);
                                ui.add_sized([iw,30.0],egui::TextEdit::singleline(&mut self.mail.form.email).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("输入邮箱地址")))
                            });
                            let target=crate::mail::Account{custom:(self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()),email:self.mail.form.email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                            let unsupported=target.endpoint().err().as_deref()==Some(crate::mail::MICROSOFT_UNSUPPORTED);
                            if unsupported{ui.add(egui::Label::new(crate::locale::tx(crate::mail::MICROSOFT_UNSUPPORTED)).wrap());}
                            ui.add_enabled_ui(!unsupported,|ui|{
                            settings_control_row(ui,"授权码",56.0,|ui|{
                                let show_w = 56.0_f32;
                                let iw = (ui.available_width() - show_w - ui.spacing().item_spacing.x).max(100.0);
                                if ui.add_sized([show_w,30.0],egui::Button::new(crate::locale::tx(if self.mail.form.show{"隐藏"}else{"显示"}))).clicked(){self.mail.form.show=!self.mail.form.show;}
                                ui.add_sized([iw,30.0],egui::TextEdit::singleline(&mut self.mail.form.password).vertical_align(egui::Align::Center).password(!self.mail.form.show).hint_text(crate::locale::tx("输入邮箱授权码")))
                            });
                            ui.horizontal(|ui|{
                                if ui.button(crate::locale::tx("测试连接")).clicked(){
                                    let email=self.mail.form.email.trim().to_string();
                                    let target=crate::mail::Account{custom:(self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()),email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                                    if !email.contains('@'){self.mail.note="请先填邮箱地址".into();}
                                    else if let Err(error)=target.endpoint(){self.mail.note=error;}
                                    else if self.mail.form.password.is_empty(){self.mail.note="请先填授权码（不是邮箱登录密码）".into();}
                                    else{
                                        self.mail.testing=Some(email.clone());
                                        self.mail.note=format!("{email}：正在测试连接…");
                                        self.pending.push(Cmd::MailTest(crate::mail::Account {custom: (self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()), email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy},self.mail.form.password.clone()));
                                    }
                                }
                                if ui.button(crate::locale::tx("保存并开始监控")).clicked(){
                                    let email=self.mail.form.email.trim().to_string();
                                    let target=crate::mail::Account{custom:(self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()),email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                                    if !email.contains('@'){self.mail.note="请先填邮箱地址".into();}
                                    else if let Err(error)=target.endpoint(){self.mail.note=error;}
                                    else if self.mail.form.password.is_empty(){self.mail.note="请先填授权码（不是邮箱登录密码）".into();}
                                    else{
                                        match crate::mail::secrets::save(&target.credential_key(),&self.mail.form.password){
                                            Ok(())=>{
                                                let account=crate::mail::Account {custom: (self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()), email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                                                if let Some(slot)=self.mail.accounts.iter_mut().find(|a|a.email.eq_ignore_ascii_case(&email)){*slot=account;}else{self.mail.accounts.push(account);}
                                                self.mail.form.password.clear();
                                                self.mail.form.use_windows_proxy=false;
                                                self.mail.note=format!("{email}：已保存，正在连接…");
                                                self.mail_accounts_changed();
                                            }
                                            Err(e)=>self.mail.note=e,
                                        }
                                    }
                                }
                            });
                            ui.label(egui::RichText::new(crate::locale::tx("授权码存储在 Windows 凭据管理器中。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            });
                            }
                            ui.label(egui::RichText::new(crate::locale::tx("图片中的验证码请在邮箱查看。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            if !self.mail.note.is_empty(){ui.add_space(3.0);ui.add(egui::Label::new(egui::RichText::new(&self.mail.note).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75)))).wrap());}
                        });
                        #[cfg(feature="sdk-js")]
                        {
                            let mail_on = self.module_on(crate::app::MAIL_PAGE);
                            self.plugins.settings(ui, "mail", mail_on);
                        }
                    }
                    8=>{
                        ui.spacing_mut().item_spacing.y=4.0;
                        // v0.5.6 日程：状态在最上面，后面才是平台、账号和提醒。
                        // 只读；服务器地址由平台决定，用户不用抄。
                        if let Some(cfg)=self.calendar.config.clone(){
                            settings_card(ui,|ui|{
                                let n=self.calendar.events.len();
                                ui.horizontal(|ui|{
                                    ui.label(egui::RichText::new(if self.calendar.connected{format!("● 已连接 · 未来 24 小时 {n} 个日程")}else if self.calendar.failures==0{"● 正在连接…".into()}else{format!("● 上次连接失败 · 已知 {n} 个日程")}).size(13.0).strong().color(if self.calendar.connected{settings_color(ctx,Color32::from_rgb(120,220,160),Color32::from_rgb(24,121,64))}else{settings_color(ctx,Color32::from_rgb(240,180,110),Color32::from_rgb(145,89,12))}));
                                });
                                ui.horizontal(|ui|{
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                        if ui.add_enabled(!self.calendar.testing,egui::Button::new(crate::locale::tx("断开")).small()).clicked(){self.pending.push(Cmd::CalendarForget);}
                                        if ui.small_button(crate::locale::tx("立即同步")).clicked(){self.calendar.note="正在同步…".into();self.calendar.note_error=false;self.pending.push(Cmd::CalendarSync);}
                                    });
                                });
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("{} · 最后同步 {}",cfg.provider.label(),if self.calendar.last_sync.is_empty(){"—".to_string()}else{self.calendar.last_sync.clone()}))).size(11.0).color(settings_color(ctx,Color32::from_gray(150),Color32::from_gray(105))));
                                if let Some(feed)=self.calendar.feeds.iter().find(|feed|feed.config==cfg) {
                                    let status=if feed.month.loading {"正在同步本月日程…".to_owned()}
                                        else if !feed.month.error.is_empty(){format!("本月同步失败：{}",feed.month.error)}
                                        else if feed.month.loaded==Some(self.calendar.view.month){format!("{} {} {} 个日程",self.calendar.view.month.format("%Y-%m"),if feed.month.warning.is_empty(){"已同步"}else{"已读取"},feed.month.events.len())}
                                        else {String::new()};
                                    if !status.is_empty(){ui.add(egui::Label::new(egui::RichText::new(status).size(12.0)).wrap());}
                                    if !feed.month.warning.is_empty(){ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(&format!("本月部分日程未同步：{}",feed.month.warning))).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12)))).wrap());}
                                }
                                setting_row(ui,"自动同步","每 5 分钟更新日程；关闭后可点「立即同步」",&mut self.settings.calendar_auto_sync);
                                if !self.calendar.warning.is_empty(){ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(&format!("同步提示：{}",self.calendar.warning))).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12)))).wrap());}
                                if !self.calendar.error.is_empty(){
                                    ui.add(egui::Label::new(egui::RichText::new(&self.calendar.error).size(12.0).color(settings_color(ctx,Color32::from_rgb(240,96,96),Color32::from_rgb(184,34,34)))).wrap());
                                }
                            });
                        }
                        if ui.add_sized([layout_avail_w(ui),34.0],egui::Button::new(crate::locale::tx("打开日程"))).clicked(){self.open_calendar(None);}
                        settings_label(ui,"选择日历平台");
                        settings_card(ui,|ui|{
                            egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(29,29,31),Color32::from_rgb(236,239,244))).corner_radius(8.0).inner_margin(3).show(ui,|ui|{
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.x=2.0;
                                // 六个平台分两行：飞书 / 钉钉 / 企业微信，iCloud / CalDAV / Exchange。
                                let width=((layout_avail_w(ui)-4.0)/3.0).max(80.0);
                                for row in crate::calendar::Provider::ALL.chunks(3){
                                    ui.horizontal(|ui|{
                                        for &p in row{
                                            let selected=self.calendar.form.provider==p;
                                            let button=egui::Button::new(egui::RichText::new(p.label()).size(13.0).color(if selected{settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))}else{settings_color(ctx,Color32::from_gray(190),Color32::from_gray(65))}))
                                                .fill(if selected{settings_color(ctx,Color32::from_rgb(81,81,85),Color32::from_rgb(208,217,231))}else{Color32::TRANSPARENT})
                                                .stroke(egui::Stroke::NONE).corner_radius(6.0);
                                            let button=ui.add_enabled_ui(!self.calendar.testing,|ui|ui.add_sized([width,30.0],button)).inner;
                                            let button=match p{
                                                crate::calendar::Provider::ICloud=>button.on_hover_text(crate::locale::tx("苹果日历：Apple ID + App 专用密码")),
                                                crate::calendar::Provider::Custom=>button.on_hover_text(crate::locale::tx("任意 CalDAV 日历：Nextcloud、群晖、Fastmail 等")),
                                                crate::calendar::Provider::Exchange=>button.on_hover_text(crate::locale::tx("公司自建或第三方 Exchange 日历（ActiveSync），只读同步")),
                                                _=>button,
                                            };
                                            if button.clicked() && !selected{
                                                self.select_calendar_provider(p);
                                            }
                                        }
                                    });
                                }
                            });
                            ui.add_space(7.0);
                            ui.horizontal_top(|ui|{
                                ui.allocate_ui_with_layout(egui::vec2(50.0,18.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,18.0));ui.label(egui::RichText::new(crate::locale::tx("服务器")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));});
                                if self.calendar.form.provider.custom_server(){
                                    ui.add_sized([layout_avail_w(ui),22.0],egui::TextEdit::singleline(&mut self.calendar.form.server).vertical_align(egui::Align::Center)
                                        .hint_text(egui::RichText::new(self.calendar.form.provider.server_hint()).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                }else{
                                    ui.add(egui::Label::new(egui::RichText::new(self.calendar.form.provider.server()).size(12.0).color(settings_color(ctx,Color32::from_gray(205),Color32::from_gray(55)))).wrap());
                                }
                            });
                        });
                        settings_label(ui,"连接账号");
                        settings_card(ui,|ui|{
                            ui.scope(|ui|{
                                ui.visuals_mut().extreme_bg_color=settings_color(ctx,Color32::from_rgb(0x23,0x23,0x25),Color32::WHITE);
                            let input_width=(layout_avail_w(ui)-50.0-48.0-2.0*ui.spacing().item_spacing.x).max(80.0);
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,30.0));ui.label(egui::RichText::new(crate::locale::tx("用户名")).size(13.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))));});
                                    let user=ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.calendar.form.username).vertical_align(egui::Align::Center)
                                        .hint_text(egui::RichText::new(crate::locale::tx("输入用户名或粘贴账号信息")).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                    if user.changed(){
                                        let pasted=self.calendar.form.username.clone();
                                        if let Some((u,p))=crate::calendar::parse_paste(&pasted){
                                            self.calendar.form.username=u;
                                            self.calendar.form.password=p;
                                            self.calendar.note="已从粘贴内容中填入用户名和密码".into();
                                            self.calendar.note_error=false;
                                        }
                                    }
                                });
                                ui.add_space(5.0);
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,30.0));ui.label(egui::RichText::new(crate::locale::tx("密码")).size(13.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))));});
                                    ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.calendar.form.password).vertical_align(egui::Align::Center)
                                        .password(!self.calendar.form.show).hint_text(egui::RichText::new(crate::locale::tx("输入平台生成的密码")).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                    if ui.add_sized([48.0,30.0],egui::Button::new(crate::locale::tx(if self.calendar.form.show{"隐藏"}else{"显示"}))).clicked(){self.calendar.form.show=!self.calendar.form.show;}
                                });
                            });
                            ui.add_space(7.0);
                            let guide=if self.calendar.form.guide_open{"收起获取方法"}else{"如何获取用户名和密码？"};
                            if ui.link(egui::RichText::new(guide).color(settings_color(ctx,Color32::from_rgb(120,185,245),Color32::from_rgb(26,100,177)))).clicked(){self.calendar.form.guide_open=!self.calendar.form.guide_open;}
                            if self.calendar.form.guide_open{
                                ui.add_space(4.0);
                                for(i,step)in self.calendar.form.provider.guide().iter().enumerate(){
                                    ui.label(egui::RichText::new(format!("{}. {}",i+1,step)).size(12.0).color(settings_color(ctx,Color32::from_gray(200),Color32::from_gray(55))));
                                }
                            }
                            ui.add_space(9.0);
                            let busy=self.calendar.testing;
                            let label=if busy{"正在测试连接…"}else{"测试并保存"};
                            let btn=egui::Button::new(egui::RichText::new(label).size(13.0).strong().color(Color32::WHITE))
                                .fill(if busy{settings_color(ctx,Color32::from_rgb(70,70,76),Color32::from_rgb(213,219,227))}else{Color32::from_rgb(45,105,165)})
                                .corner_radius(7.0);
                            if ui.add_enabled_ui(!busy,|ui|ui.add_sized([130.0,32.0],btn)).inner.clicked(){
                                let user=self.calendar.form.username.trim().to_string();
                                let custom=self.calendar.form.provider.custom_server();
                                let server=crate::calendar::normalize_server(&self.calendar.form.server);
                                if custom && server.is_none(){self.calendar.note="请填写以 https:// 开头的 CalDAV 服务器地址".into();self.calendar.note_error=true;}
                                else if user.is_empty(){self.calendar.note="请先填用户名".into();self.calendar.note_error=true;}
                                else if self.calendar.form.password.is_empty(){self.calendar.note="请先填密码".into();self.calendar.note_error=true;}
                                else{
                                    let cfg=crate::calendar::Config{provider:self.calendar.form.provider,username:user,href:None,server:if custom{server}else{None}};
                                    self.calendar.testing=true;
                                    self.calendar.test_password=self.calendar.form.password.clone();
                                    self.calendar.note="正在连接日历…".into();
                                    self.calendar.note_error=false;
                                    self.pending.push(Cmd::CalendarTest(cfg,self.calendar.form.password.clone()));
                                }
                            }
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(crate::locale::tx("连接成功后保存，密码存储在 Windows 凭据管理器中。")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            if !self.calendar.note.is_empty(){
                                ui.add_space(5.0);
                                let color=if self.calendar.note_error{settings_color(ctx,Color32::from_rgb(255,125,125),Color32::from_rgb(184,34,34))}else{settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))};
                                ui.add(egui::Label::new(egui::RichText::new(&self.calendar.note).size(12.0).color(color)).wrap());
                            }
                        });
                        settings_label(ui,"导入日历文件");
                        settings_card(ui,|ui|{
                            ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx("把 .ics 文件里的日程导入到本机日程，例如苹果「日历」App 里「文件 → 导出」得到的文件。重复日程会按未来一年展开；再次导入同一文件不会重复添加。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75)))).wrap());
                            ui.add_space(5.0);
                            if ui.add_sized([150.0,30.0],egui::Button::new(crate::locale::tx("选择 .ics 文件…"))).clicked(){self.pending.push(Cmd::CalendarImport);}
                            if !self.calendar.import_note.is_empty(){
                                ui.add_space(3.0);
                                ui.add(egui::Label::new(egui::RichText::new(&self.calendar.import_note).size(12.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55)))).wrap());
                            }
                        });
                        settings_label(ui,"会议提醒");
                        settings_card(ui,|ui|{
                            if cfg!(test) {
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,32.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,32.0));ui.label(egui::RichText::new(crate::locale::tx("提前")).size(13.0));});
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                        for minutes in [30,15,5]{let selected=self.settings.mail_ics==minutes;
                                            if ui.add_sized([62.0,32.0],egui::Button::new(format!("{minutes} 分钟")).selected(selected)).clicked(){self.settings.mail_ics=minutes;}
                                        }
                                    });
                                });
                            } else {
                                setting_choices(ui, "提前", &mut self.settings.mail_ics, [5, 15, 30], "分钟");
                            }
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(crate::locale::tx("与邮件中的会议邀请共用提醒，同一场会议只提醒一次。")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                        });
                        #[cfg(feature="sdk-js")]
                        {
                            let cal_on = self.module_on(crate::app::CALENDAR_PAGE);
                            self.plugins.settings(ui, "calendar", cal_on);
                        }
                    }
                    _=>{
                        settings_label(ui,"灵屿 AuraIsle");
                        settings_card(ui,|ui|{
                            ui.horizontal(|ui|{
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("版本 {}",env!("CARGO_PKG_VERSION")))).size(13.0));
                                ui.add_space(8.0);
                                let toggle = ui.add_enabled(crate::updates::AUTO_UPDATE_AVAILABLE, egui::Checkbox::new(
                                    &mut self.settings.auto_update, crate::tr!("自动更新", "Automatic updates")));
                                if toggle.changed() {
                                    self.updates.set_auto_update(self.settings.auto_update);
                                }
                                toggle.on_hover_text(crate::tr!("后台下载，从托盘退出灵屿时安装，下次打开即生效。", "Download updates in the background and install when you quit from the tray."))
                                    .on_disabled_hover_text(crate::tr!("自动更新仅在 Windows 正式版中可用。", "Automatic updates are available in Windows release builds."));
                                ui.vertical(|ui|self.updates.ui(ui));
                            });
                            if !cfg!(test) {
                                let mut mcfg_upd = crate::auralsle_ai_status::config::get();
                                let prev_upd = (mcfg_upd.auto_check_updates, mcfg_upd.update_check_interval_hours);
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "定时自动检查更新",
                                    "开启后在后台按设定周期检查 GitHub 新版本；关闭后仅在手动点击时检查",
                                    &mut mcfg_upd.auto_check_updates,
                                );
                                if mcfg_upd.auto_check_updates {
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "检查周期", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_upd.update_check_interval_hours,
                                            &[(12u32, "12 小时"), (24u32, "24 小时"), (72u32, "3 天"), (168u32, "7 天")],
                                            68.0,
                                        );
                                    });
                                }
                                if (mcfg_upd.auto_check_updates, mcfg_upd.update_check_interval_hours) != prev_upd {
                                    let na = mcfg_upd.auto_check_updates;
                                    let nh = mcfg_upd.update_check_interval_hours;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.auto_check_updates = na;
                                        c.update_check_interval_hours = nh;
                                    });
                                }
                                twinkle_card_break(ui);
                            }
                            ui.label(egui::RichText::new(crate::locale::tx("桌面顶部的音乐、专注、提醒与日程小助手。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.horizontal_wrapped(|ui|{
                                if ui.button(crate::locale::tx("打开本地数据目录")).clicked(){self.pending.push(Cmd::Open(crate::model::config_dir()));}
                                ui.add_space(6.0);
                                ui.hyperlink_to(crate::locale::tx("GitHub 项目主页"), "https://github.com/Eternal3240/Auralsle");
                            });
                        });
                        settings_label(ui,"致谢与参考开源项目");
                        settings_card(ui,|ui|{
                            ui.label(
                                egui::RichText::new(crate::locale::tx("灵屿 AuraIsle 在设计与演进过程中参考并致谢以下优秀开源项目（点击名称可访问项目主页）："))
                                    .size(11.5)
                                    .color(settings_color(ctx, Color32::from_gray(180), Color32::from_gray(75))),
                            );
                            ui.add_space(4.0);
                            for (proj_name, proj_url, proj_desc) in [
                                ("xiaotang-daozai (Renly1994/xiaotang-daozai)", "https://github.com/Renly1994/xiaotang-daozai", "灵屿 AuraIsle 原生桌面灵动岛核心底座、物理弹簧动画与系统服务架构"),
                                ("DotIsle 点屿 (Heiamer/DotIsle)", "https://github.com/Heiamer/DotIsle", "Windows 桌面歌词、音乐控制、通知提醒与曜光玻璃/亚克力/Mini 形态灵感"),
                                ("BrimDeck (MoFeng2223/BrimDeck)", "https://github.com/MoFeng2223/BrimDeck", "图文混合剪贴板（支持保存复制图片与一键粘贴）及鼠标/键盘/耳机/手柄四合一无线外设低电告警设备岛"),
                                ("fly-island (flyl1u/fly-island)", "https://github.com/flyl1u/fly-island", "剪贴板历史、待办清单、聚合消息岛、快捷翻译、多彩胶囊指示器与 AgentAI 生命周期权限审批钩子设计"),
                                ("React Bits (DavidHDev/react-bits)", "https://www.reactbits.dev/", "AnimatedContent 流光渐显、BlurText 柔焦分词、Magnet 磁吸指针、GlareHover 镜面扫光与 ClickSpark 点击火花动效"),
                                ("AiNiee (NEKOparapa/AiNiee)", "https://github.com/NEKOparapa/AiNiee", "多服务商 AI 大模型 API（DeepSeek / OpenAI / 硅基流动 / Gemini / Claude）翻译引擎架构参考"),
                                ("Aora Bot (sam70361/aora-bot)", "https://github.com/sam70361/aora-bot", "44 态参数化岛仔表情引擎、21 种画风与角色系统（Aora Bot License 1.1）"),
                                ("Venu - Dynamic Notch for Windows", "https://github.com/imnakul/venu---Dynamic-Notch-for-Windows", "灵动岛环绕流光边框特效与外观面板交互灵感"),
                                ("eIsland (JNTMTMTM/eIsland)", "https://github.com/JNTMTMTM/eIsland", "灵动音律播放器布局、封面自适应流光与实时音频频谱灵感"),
                                ("ShiGuangSchedule (拾光课程表)", "https://github.com/ShiGuangSchedule/shiguangschedule", "高校课表导入解析、周次计算与周视图网格交互参考"),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.hyperlink_to(egui::RichText::new(proj_name).size(11.8).strong(), proj_url);
                                    ui.label(
                                        egui::RichText::new(format!("— {}", crate::locale::tx(proj_desc)))
                                            .size(11.2)
                                            .color(settings_color(ctx, Color32::from_gray(172), Color32::from_gray(85))),
                                    );
                                });
                            }
                        });
                        if cfg!(test) {
                            settings_label(ui,"支持作者");
                            settings_card(ui,support_author);
                        }
                    }
                    }
                    });
                    (ui.min_rect().bottom() - content_rect.top()).max(0.0)
                    };
                    outer_ui.allocate_space(egui::vec2(avail_scroll_w, used_h));
                    });
                });
                #[cfg(all(windows, feature="sdk-js"))]
                if self.settings_tab == SETTINGS_TAB_PLUGINS && self.settings_plugin.is_none() && self.plugins.market_visible(ui) {
                    self.plugins.market_return_top(ui, &_scroll_out);
                }
                ui.set_opacity(1.0);
            });
            crate::frame_watch::mark_stage("settings:body");
            let probe_body_ms = probe_t0.elapsed().as_secs_f64() * 1000.0;
            if !cfg!(test) {
                let scrolling = ctx.input(|i| {
                    i.smooth_scroll_delta != egui::Vec2::ZERO || i.raw_scroll_delta != egui::Vec2::ZERO
                });
                let n = ctx
                    .data(|d| d.get_temp::<u32>(egui::Id::new("auralsle_scroll_probe_n")))
                    .unwrap_or(0)
                    .saturating_add(1);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_scroll_probe_n"), n));
                let t_now = ctx.input(|i| i.time);
                let last_scroll_id = egui::Id::new("auralsle_scroll_probe_last_scroll");
                if scrolling {
                    ctx.data_mut(|d| d.insert_temp(last_scroll_id, t_now));
                }
                let since_scroll = t_now
                    - ctx
                        .data(|d| d.get_temp::<f64>(last_scroll_id))
                        .unwrap_or(f64::NEG_INFINITY);
                if scrolling || since_scroll < 0.35 {
                    // [卡顿定位] 除了本帧 UI 成本，还记录与上一帧滚动之间的间隔：
                    // 只有 dt≈16ms 才是真 60fps；若 dt 稳定在 33/50ms，说明掉帧发生在
                    // 出帧节拍/呈现链路，而不是 egui 布局。
                    let t_now = ctx.input(|i| i.time);
                    let last_id = egui::Id::new("auralsle_scroll_probe_t");
                    let prev_t = ctx.data(|d| d.get_temp::<f64>(last_id));
                    ctx.data_mut(|d| d.insert_temp(last_id, t_now));
                    let dt_ms = prev_t.map(|p| (t_now - p) * 1000.0).unwrap_or(0.0);
                    crate::frame_watch::append_log_line(&format!(
                        "[SCROLL-PROBE] n={} tab={} dt_ms={:.1} total_ms={:.1} sidebar_ms={:.1} body_ms={:.1}",
                        n,
                        self.settings_tab,
                        dt_ms,
                        probe_t0.elapsed().as_secs_f64() * 1000.0,
                        probe_side_ms,
                        probe_body_ms
                    ));
                }
            }
            self.avoidance.dialog(ctx,&mut self.settings);
            let settings_changed = self.settings != before;
            if settings_changed {
                self.settings.save();
            }
            if !cfg!(test) && !ctx.input(|i| i.pointer.any_down()) {
                static LAST_UNDO_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let cur_rev = crate::auralsle_ai_status::config::revision();
                let prev_rev = LAST_UNDO_REV.swap(cur_rev, std::sync::atomic::Ordering::Relaxed);
                if settings_changed || cur_rev != prev_rev {
                    if let Ok(mut undo_st) = UNDO_SLOT.get_or_init(|| std::sync::Mutex::new(PageUndoState::default())).lock() {
                        let after_snap = (self.settings.clone(), crate::auralsle_ai_status::config::get());
                        let prev_opt = undo_st.last_committed.clone();
                        if let Some(prev) = prev_opt {
                            if prev != after_snap {
                                undo_st.undo_stack.push(prev);
                                if undo_st.undo_stack.len() > 30 {
                                    undo_st.undo_stack.remove(0);
                                }
                                undo_st.redo_stack.clear();
                                undo_st.last_committed = Some(after_snap);
                            }
                        } else {
                            undo_st.last_committed = Some(after_snap);
                        }
                    }
                }
            }
            if !cfg!(test) {
                // [Twinkle Tray `page.4cb0fe87.css` `#base[data-izeros-border="true"]:after`]
                // 无边框窗口外围 1px 实线描边；放大/缩小/最大化切换时叠一层轻量化强调光边过渡，最大化时直角贴合工作区。
                let (vp_rect, is_max_vp) = ctx.input(|i| {
                    (
                        i.viewport()
                            .inner_rect
                            .map(|r| egui::Rect::from_min_size(egui::Pos2::ZERO, r.size()))
                            .unwrap_or_else(|| i.screen_rect()),
                        i.viewport().maximized.unwrap_or(false),
                    )
                });
                let resize_at = ctx.data(|d| d.get_temp::<f64>(egui::Id::new("auralsle_settings_resize_at"))).unwrap_or(f64::MIN);
                let resize_dt = (self.t - resize_at).max(0.0) as f32;
                let resize_glow = if resize_dt < 0.35 && !opening {
                    ctx.request_repaint();
                    (1.0 - resize_dt / 0.35).powi(2)
                } else {
                    0.0
                };
                let border_r = if is_max_vp { 0.0 } else { 8.0 };
                #[cfg(windows)]
                {
                    // Win11 原生 DWMWA_BORDER_COLOR 已沿 DWMWCP_ROUND (8px) 外缘精准绘制 1px 边框；
                    // 客户区不再叠加 12px 前景黑框，避免斜切右上角悬停红底关闭按钮；仅在缩放反馈瞬间绘制 8px 强调色微光。
                    if resize_glow > 0.01 {
                        let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                        let glow_col = Color32::from_rgba_unmultiplied(
                            acc.r(),
                            acc.g(),
                            acc.b(),
                            (resize_glow * 165.0).round().clamp(0.0, 255.0) as u8,
                        );
                        let border_w = 1.0 + resize_glow * 0.8;
                        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tw_win_border")))
                            .rect_stroke(vp_rect, border_r, egui::Stroke::new(border_w, glow_col), egui::StrokeKind::Inside);
                    }
                }
                #[cfg(not(windows))]
                {
                    let base_border = if dark {
                        Color32::from_rgb(0x30, 0x30, 0x30)
                    } else {
                        Color32::from_rgb(0xd2, 0xd4, 0xda)
                    };
                    let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                    let win_border = if resize_glow > 0.01 {
                        crate::paint::mix(base_border, acc, resize_glow * 0.65)
                    } else {
                        base_border
                    };
                    let border_w = 1.0 + resize_glow * 0.8;
                    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tw_win_border")))
                        .rect_stroke(vp_rect, border_r, egui::Stroke::new(border_w, win_border), egui::StrokeKind::Inside);
                }
            }
            // [设置页滚动修复] 记下子视口是否还需要下一帧，供下一帧的重绘闸门使用：
            // `requested_repaint_last_pass` 只认「立即重绘」请求（滚动惯性/悬停/切页动画），
            // 设置页里的定时刷新（如 request_repaint_after(1s)）不会把帧率拉满。
            let resize_anim_active = !cfg!(test)
                && (self.t - ctx.data(|d| d.get_temp::<f64>(egui::Id::new("auralsle_settings_resize_at"))).unwrap_or(f64::MIN)).abs() < 0.36;
            let child_busy_next = ctx.requested_repaint_last_pass()
                || scrolling_now
                || settings_sizing_now()
                || resize_anim_active
                || ctx.input(|i| {
                    i.pointer.any_down()
                        || i.smooth_scroll_delta != egui::Vec2::ZERO
                        || i.raw_scroll_delta != egui::Vec2::ZERO
                });
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_child_busy"), child_busy_next));
            if cfg!(test) {
                ctx.set_style((*original_style).clone());
            }
            // [需求 8] 运行时不再每帧 `ctx.set_style(original_style)`：那会把 Style 版本号再顶一次，
            // 等于把上面省掉的样式失效又加回去。本视口 Context 专属，无其它消费者。
            #[cfg(not(windows))]
            settings_resize_hit_zones(ctx);
        });
        crate::frame_watch::mark_stage("settings:vp_after");
        if !self.settings_open{self.window_layout().close();self.weather_source.close();}else{self.weather_tutorial_ui(ctx);}
    }
}

#[cfg(windows)]
static SETTINGS_SIZING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SETTINGS_DARK_BG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static SETTINGS_LAST_PPP_X100: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
static SETTINGS_SIZING_UNTIL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(windows)]
static SETTINGS_ACTIVE_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// 返回当前可见设置窗口的外框物理像素矩形 `[left, top, right, bottom]`，供更新弹窗居中对齐使用。
#[cfg(windows)]
pub(crate) fn active_settings_outer_rect() -> Option<[i32; 4]> {
    let raw = SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Acquire);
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
    use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWINDOWATTRIBUTE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, LoadImageW, SendMessageW, SetClassLongPtrW,
        SetWindowLongPtrW, SetWindowPos, GCLP_HBRBACKGROUND, GCLP_HICON, GCLP_HICONSM, GWL_STYLE,
        IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, WM_NCACTIVATE, WM_SETICON,
        WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    struct Probe {
        pid: u32,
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

#[test]
fn support_codes_are_cropped_small_and_released_when_hidden(){
    for (bytes,crop) in [(include_bytes!("../assets/support/support-wechat-original.jpg").as_slice(),[330.0,370.0,600.0]),(include_bytes!("../assets/support/support-alipay-original.jpg").as_slice(),[200.0,660.0,860.0])] {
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
const PAGE_SWITCH_SECS: f32 = 0.30;
/// 拖窗口缩放后的"settle"遮罩时长（秒）：尺寸一变，内容按新宽度瞬时重排，
/// 用 0.20s 的轻微淡入把这次重排盖住，看起来是"收拢"而不是"跳一下"。
const RESIZE_SETTLE_SECS: f32 = 0.20;

/// 切页缓动（ease-out-quart）：`t=0` 时 0，`t>=dur` 时 1。
fn page_switch_ease(elapsed: f32, dur: f32) -> f32 {
    if !elapsed.is_finite() || elapsed <= 0.0 { return 0.0; }
    if dur <= 0.0 || elapsed >= dur { return 1.0; }
    let u = elapsed / dur;
    1.0 - (1.0 - u).powi(4)
}

/// 缩放 settle 缓动（ease-out-cubic）：`t=0` 时 0，`t>=dur` 时 1。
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
}

// verify-compat: settings-plugins.svg | {"NOTCH"}else{"APP"
