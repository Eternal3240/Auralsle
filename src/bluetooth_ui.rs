//! 无线设备电量环：展开页、详情、常驻条和侧边岛。
//! 动效只在展开时出现（充电流光、低电量呼吸、一次性事件）；常驻条保持静止，不抢注意力。
use crate::{anim,app::{App,Env,BLUETOOTH_PAGE},bt::{BatterySource,Device,DeviceKind},paint::{self,Card,H},theme::{self,W},bar_layout};
use eframe::egui::Color32;
use std::f32::consts::{PI,TAU};
use std::time::Instant;

/// 一次性事件的起始时间（秒，取 App::t）。
#[derive(Clone,Debug,Default)]
pub(crate) struct WirelessFx {
    /// 电量变化：从哪个百分比缓动过来。
    pub morph:Option<(u8,f64)>,
    last_level:Option<(BatterySource,u8)>,
    last_charge:Option<ChargeReport>,
    band_level:u8,
    morph_from_band:u8,
    pub plug:Option<f64>,
    pub unplug:Option<f64>,
    pub full:Option<f64>,
    /// 跌进橙色或红色时，图标左右轻晃。
    pub nudge:Option<f64>,
}
#[derive(Clone,Copy,Debug)]
struct ChargeReport { charging:bool, level:u8, at:Instant }
const FLOW:f64=1.8;
const ENTER:f32=0.9;
const STAGGER:f32=0.07;
const LINKED:&str="已连接";
const RECEIVER_NOTE:&str="2.4G 接收器 · 电量未知";
const NO_BATTERY_NOTE:&str="设备没有提供电量";
/// 连上后这么久还没有电量读数，就当作设备不提供电量。新连接会立即读一次，读数通常几秒内到。
const READ_GRACE:f64=15.0;

fn charge_state(device:&Device,fx:Option<&WirelessFx>)->Option<bool> {
    let now=Instant::now();
    if device.stale_at(now) {return None;}
    device.reading.as_ref().and_then(|r|r.charging).or_else(|| {
        let (charging, observed)=device.charging_only?;
        (now.saturating_duration_since(observed)<=crate::bt::FRESH_FOR).then_some(charging)
    }).or_else(|| {
        (!device.parts.is_empty()).then(|| device.parts.iter().any(|(_, _, chg)| *chg))
    }).or_else(|| {
        let report=fx?.last_charge?;
        (now.saturating_duration_since(report.at)<=crate::bt::FRESH_FOR).then_some(report.charging)
    })
}

fn charging(device:&Device,fx:Option<&WirelessFx>)->bool {
    charge_state(device,fx)==Some(true)
}
fn stale(device:&Device)->bool {device.stale_at(Instant::now())}
/// 绿 ≥50 · 黄 20–49 · 橙 10–19 · 红 <10。
#[allow(dead_code)]
pub(crate) fn level_color(level:u8)->Color32 {
    band_color(band(level))
}
fn band(level:u8)->u8 {if level>=50 {3} else if level>=20 {2} else if level>=10 {1} else {0}}
fn band_color(value:u8)->Color32 {[theme::RED,theme::ORANGE,theme::YELLOW,theme::GREEN][value as usize]}
fn display_band(device:&Device,fx:Option<&WirelessFx>)->Option<u8> {
    device.battery.map(|level|fx.filter(|f|f.last_level.is_some()).map_or_else(||band(level),|f|band(f.band_level)))
}
pub(crate) fn color(device:&Device,fx:Option<&WirelessFx>)->Color32 {
    display_band(device,fx).filter(|_|!stale(device)).map_or(theme::DIM,band_color)
}
fn low(device:&Device,fx:Option<&WirelessFx>)->bool {
    !stale(device)&&!charging(device,fx)&&display_band(device,fx).is_some_and(|b|b<2)
}

/// 闪电由两个三角拼成（填充多边形只支持凸形）。设计稿坐标系 12×16。
fn bolt(c:&Card,cx:f32,cy:f32,h:f32,col:Color32) {
    if h<=0.2 {return;}
    let s=h/16.0;let p=|x:f32,y:f32|(cx+(x-6.0)*s,cy+(y-8.0)*s);
    c.poly(&[p(7.6,0.6),p(1.2,9.0),p(7.0,9.0)],col);
    c.poly(&[p(4.2,15.4),p(10.8,6.8),p(5.0,6.8)],col);
}
/// 充电标识的缩放：接电时弹出、拔电时缩回；展开时跟流光同拍跳一下。
fn bolt_scale(device:&Device,fx:Option<&WirelessFx>,t:f64,live:bool)->f32 {
    let is_charging=charging(device,fx);
    let fx=fx.filter(|_|live).cloned().unwrap_or_default();
    if !is_charging {
        return fx.unplug.map_or(0.0,|at|{let k=((t-at)/0.35) as f32;if k<1.0 {1.0-anim::clamp01(k)}else{0.0}});
    }
    if let Some(at)=fx.plug {
        let k=((t-at)/0.55) as f32;
        if (0.0..1.0).contains(&k) {return if k<0.6 {k/0.6*1.35}else{1.35-0.35*(k-0.6)/0.4};}
    }
    if !live||device.battery==Some(100) {return 1.0;}
    let u=((t%FLOW)/FLOW) as f32;
    if u<0.82 {1.0} else if u<0.91 {1.0+0.22*(u-0.82)/0.09} else {1.22-0.22*(u-0.91)/0.09}
}

/// linked：已连接但没有电量可看（2.4G 接收器，或确认不报电量的设备），画蓝色连接环。
struct RingSpec {r:f32,w:f32,icon:f32,live:bool,enter:f32,hover:bool,linked:bool}

/// 弧线从 12 点钟顺时针。展开时叠加：低电量呼吸、充电流光与弧端闪点、接电/充满波纹、充满扫光、跌档晃动。
fn ring(c:&Card,cx:f32,cy:f32,spec:&RingSpec,device:&Device,fx:Option<&WirelessFx>,t:f64) {
    let rr=spec.r-spec.w/2.0;let chg=charging(device,fx);
    let mut track=if spec.hover {paint::mix(theme::TRACK,theme::WHITE,0.18)} else {theme::TRACK};
    let critical=display_band(device,fx)==Some(0);
    let is_low=low(device,fx);
    let mut col=color(device,fx);
    let fx=fx.filter(|_|spec.live);
    if spec.live&&critical&&!stale(device)&&!chg {track=paint::mix(track,theme::RED,0.22);}
    match device.battery {
        // 已连接无电量：轨道中线压一条细蓝环，表示“连着”，不表示电量。
        None if spec.linked=>{c.ring_centered(cx,cy,rr,spec.w,track);c.ring_centered(cx,cy,rr,spec.w*0.5,paint::alpha(theme::LINK,0.9));}
        // 虚线只留给“正在读取”。
        None=>for i in 0..24 {let a=i as f32/24.0*TAU;c.arc(cx,cy,rr,a,a+TAU/24.0*0.42,spec.w*0.8,track);},
        Some(_)=>c.ring_centered(cx,cy,rr,spec.w,track),
    }
    let target=device.battery.map_or(0.0,|b|b as f32/100.0);
    let mut frac=target;
    if let Some(fx)=fx {
        if let Some((from,at))=fx.morph {
            let k=anim::clamp01(((t-at)/0.8) as f32);
            if k<1.0 {
                let e=anim::ease_out_cubic(k);frac=from as f32/100.0+(target-from as f32/100.0)*e;
                if !stale(device) {col=paint::mix(band_color(fx.morph_from_band),col,e);}
            }
        }
    }
    frac*=anim::ease_out_cubic(spec.enter);
    if spec.live&&is_low {
        // 呼吸用混向轨道色代替透明度，弧线和圆头叠在一起时不会出现深色接缝。
        let period=if critical {1.3} else {2.6};
        let k=0.5-0.5*((t/period) as f32*TAU).cos();col=paint::mix(col,track,0.6*k);
    }
    let a0=-PI/2.0;let a1=a0+TAU*frac;
    if frac>0.002 {
        c.arc(cx,cy,rr,a0,a1,spec.w,col);
        for a in [a0,a1] {c.circle(cx+rr*a.cos(),cy+rr*a.sin(),spec.w/2.0,col);}
    }
    if let Some(fx)=fx.filter(|_|spec.live) {
        for at in [fx.plug,fx.full].into_iter().flatten() {
            for i in 0..2 {
                let k=((t-at) as f32-i as f32*0.9)/0.9;
                if (0.0..1.0).contains(&k) {c.ring_centered(cx,cy,spec.r*(0.95+0.5*k),(spec.w*0.5).max(1.0),paint::alpha(col,0.85*(1.0-k)));}
            }
        }
        if let Some(at)=fx.full {
            let k=((t-at)/1.1) as f32;
            if (0.0..1.0).contains(&k) {let e=anim::ease_in_out(k);let s=a0+e*TAU;c.arc(cx,cy,rr,s,s+0.14*TAU,spec.w,paint::alpha(paint::mix(col,theme::WHITE,0.7),1.0-k));}
        }
    }
    if spec.live&&chg&&frac<0.999&&spec.enter>=1.0&&frac>0.02 {
        let span=TAU*frac;let seg=(0.1*TAU).min(span*0.5);
        let u=((t%FLOW)/FLOW) as f32;let e=anim::ease_in_out(u);
        let fade=anim::smoothstep(0.0,0.15,u)*(1.0-anim::smoothstep(0.85,1.0,u))*0.95;
        let s=a0+e*(span-seg);
        c.arc(cx,cy,rr,s,s+seg,spec.w,paint::alpha(paint::mix(col,theme::WHITE,0.65),fade));
        if u>0.8 {
            let k=(u-0.8)/0.2;let (scale,op)=if k<0.5 {(0.3+1.2*k/0.5,k/0.5)} else {(1.5-0.5*(k-0.5)/0.5,1.0-(k-0.5)/0.5)};
            c.circle(cx+rr*a1.cos(),cy+rr*a1.sin(),spec.w*0.55*scale,paint::alpha(paint::mix(col,theme::WHITE,0.6),op));
        }
    }
    let mut dx=0.0;
    if let Some(at)=fx.and_then(|fx|fx.nudge).filter(|_|spec.live) {
        let e=(t-at) as f32;if (0.0..1.2).contains(&e) {dx=2.5*(e/0.6*TAU).sin()*(1.0-e/1.2);}
    }
    let tint=if (stale(device)&&!spec.linked)||!device.connected {theme::DIM} else {theme::WHITE};
    // 只有没读到电量的 2.4G 接收器才在环底显示角标；常驻小环里不画。
    let chip=device.kind==DeviceKind::Receiver24G&&device.battery.is_none()&&spec.r>=15.0;
    let dy=if chip {-spec.r*0.08} else {0.0};
    crate::extras::device_icon_tinted(c,device.icon_kind(),cx-spec.icon/2.0+dx,cy-spec.icon/2.0+dy,spec.icon,tint);
    if chip {
        let k=if spec.r>35.0 {1.4} else {1.0};
        let (w,h)=(28.0*k,14.0*k);let y=cy+spec.r-h/2.0+spec.r*0.08;
        c.fill(cx-w/2.0-2.0,y-h/2.0-2.0,w+4.0,h+4.0,h/2.0+2.0,Color32::BLACK);
        c.fill(cx-w/2.0,y-h/2.0,w,h,h/2.0,theme::LINK);
        c.centered_text(cx,y,"2.4G",9.0*k,W::Bold,theme::WHITE,H::Center);
    }
}

fn battery_percent(percent:u8,reading:Option<&crate::bt::BatteryReading>)->String {
    let marker=if reading.is_some_and(|reading|reading.approximate) {"≈"} else {""};
    format!("{marker}{percent}%")
}
fn battery_label(device:&Device)->String {
    device.battery.map_or_else(||"未上报电量".into(),|percent|battery_percent(percent,device.reading.as_ref()))
}

/// 百分比（充电时前面带闪电）。centered 时整组以 x 居中，否则从 x 左对齐。返回总宽。
fn reading(c:&Card,x:f32,cy:f32,size:f32,device:&Device,fx:Option<&WirelessFx>,t:f64,live:bool,enter:f32,centered:bool,linked:bool)->f32 {
    if linked&&device.battery.is_none() {
        let label=if charging(device,fx) {"充电中"} else {LINKED};
        let size=size*0.87;let tw=c.text_w(label,size,W::Semibold);
        c.centered_text(if centered {x-tw/2.0} else {x},cy,label,size,W::Semibold,theme::LINK_SOFT,H::Left);
        return tw;
    }
    let col=color(device,fx);
    let text=match device.battery {
        None=>"···".to_string(),
        Some(level)=>{
            let mut shown=level as f32;
            if let Some((from,at))=fx.filter(|_|live).and_then(|fx|fx.morph) {
                let k=anim::clamp01(((t-at)/0.8) as f32);shown=from as f32+(level as f32-from as f32)*anim::ease_out_cubic(k);
            }
            let progress=if device.kind==DeviceKind::Receiver24G {1.0} else {anim::ease_out_cubic(enter)};
            battery_percent((shown*progress).round() as u8,device.reading.as_ref())
        }
    };
    let weight=if device.battery.is_some()&&!stale(device) {W::Bold} else {W::Semibold};
    let tw=c.text_w(&text,size,weight);
    let scale=bolt_scale(device,fx,t,live);
    let bw=if scale>0.0 {size*0.62+2.0} else {0.0};
    let left=if centered {x-(tw+bw)/2.0} else {x};
    if scale>0.0 {bolt(c,left+size*0.31,cy,size*0.84*scale,col);}
    c.centered_text(left+bw,cy,&text,size,weight,col,H::Left);
    tw+bw
}

/// 读数时长：1 分钟内按秒，1 小时内按分钟，1 天内按小时（带零头分钟），再往上按天。
pub(crate) fn duration_text(secs:u64)->String {
    let (minutes,hours,days)=(secs/60,secs/3600,secs/86400);
    if secs<60 {format!("{secs} 秒")}
    else if hours==0 {format!("{minutes} 分钟")}
    else if days==0 {if minutes%60==0 {format!("{hours} 小时")} else {format!("{hours} 小时 {} 分钟",minutes%60)}}
    else {format!("{days} 天")}
}
fn reading_age(device:&Device)->Option<String> {
    let reading=device.reading.as_ref()?;
    let secs=match reading.source {
        BatterySource::Windows=>reading.observed.saturating_duration_since(reading.value_since).as_secs(),
        BatterySource::Gatt
        | BatterySource::UsbReceiver
        | BatterySource::AppleAdvert
        | BatterySource::Gaming
        | BatterySource::PhoneLink
        | BatterySource::Hid => reading.observed.elapsed().as_secs(),
    };
    let age=duration_text(secs);
    Some(match reading.source {
        BatterySource::Windows if secs==0=>"刚读到".into(),
        BatterySource::Windows=>format!("读数已保持 {age}"),
        BatterySource::Gatt
        | BatterySource::UsbReceiver
        | BatterySource::AppleAdvert
        | BatterySource::Gaming
        | BatterySource::PhoneLink
        | BatterySource::Hid => format!("{age}前读取"),
    })
}

/// 只识别到接收器不代表读到了外设电量；蓝牙设备原有的手动固定规则不变。
fn wireless_resident_eligible(device:&Device)->bool {
    device.kind!=DeviceKind::Receiver24G
        || (device.connected&&device.battery.is_some()&&!stale(device))
}

fn protocol_badge(device: &Device) -> (&'static str, Color32) {
    if device.connected && device.battery.is_none() && device.kind == DeviceKind::Receiver24G {
        return ("2.4G", Color32::from_rgb(56, 189, 248));
    }
    if let Some(r) = device.reading.as_ref() {
        return match r.source {
            BatterySource::UsbReceiver => ("2.4G", Color32::from_rgb(56, 189, 248)),
            BatterySource::Windows | BatterySource::Gatt | BatterySource::AppleAdvert => {
                ("蓝牙", Color32::from_rgb(96, 165, 250))
            }
            BatterySource::Gaming => ("手柄", Color32::from_rgb(167, 139, 250)),
            BatterySource::PhoneLink => ("手机", Color32::from_rgb(52, 211, 153)),
            BatterySource::Hid => ("HID", Color32::from_gray(175)),
        };
    }
    if device.id.starts_with("hecate-g3m:")
        || device.id.starts_with("usb24g:")
        || device.id.starts_with("compx:")
        || device.id.starts_with("VOLTIDE_")
    {
        return ("2.4G · 休眠", Color32::from_rgb(56, 189, 248));
    }
    if device.connected {
        ("在线", theme::DIM)
    } else {
        ("已断开", theme::DIM)
    }
}

impl App {
    /// 展开页入场进度：每台设备错开 70ms，0.9s 画完。
    fn wireless_enter(&self,index:usize)->f32 {
        self.wireless_enter_at.map_or(1.0,|at|anim::clamp01(((self.t-at) as f32-index as f32*STAGGER)/ENTER))
    }
    /// 展开页是否需要持续重绘：入场、充电流光、低电量呼吸或一次性事件进行中。
    pub(crate) fn wireless_animating(&self)->bool {
        if !(self.open && (self.page == BLUETOOTH_PAGE || (self.page == crate::app::BATTERY_PAGE && self.battery_island_tab == 1))) {return false;}
        self.wireless_enter_at.is_some_and(|at|self.t-at<ENTER as f64+0.5)
            || self.wireless_devices.iter().any(|d|{let fx=self.wireless_fx.get(&d.id);d.connected&&(charging(d,fx)||low(d,fx))})
            || self.wireless_fx.values().any(|fx|[fx.morph.map(|m|m.1),fx.plug,fx.unplug,fx.full,fx.nudge].into_iter().flatten().any(|at|self.t-at<2.0))
    }
    /// 已连接但没有电量可看：接收器一插上就是；其他设备连上超过 READ_GRACE 仍没读数才算。
    fn wireless_linked(&self,device:&Device)->bool {
        device.connected&&device.battery.is_none()&&(device.kind==DeviceKind::Receiver24G
            ||self.wireless_seen_at.get(&device.id).is_none_or(|at|self.t-at>=READ_GRACE))
    }
    /// 对比新旧快照，记录一次性动效并按需在岛上提示。
    pub(crate) fn track_wireless_changes(&mut self,next:&[Device]) {
        let now=self.t;
        self.wireless_seen_at.retain(|id,_|next.iter().any(|d|d.connected&&d.id==*id));
        for device in next.iter().filter(|d|d.connected) {self.wireless_seen_at.entry(device.id.clone()).or_insert(now);}
        self.wireless_fx.retain(|id,_|next.iter().any(|d|d.connected&&d.id==*id));
        self.wireless_alerted.retain(|_,at|now-*at<600.0);
        for device in next.iter().filter(|d|d.connected&&!stale(d)) {
            let Some(r)=device.reading.as_ref() else {continue};
            let fx=self.wireless_fx.entry(device.id.clone()).or_default();
            let was=fx.last_charge;
            let mut events=vec![];
            match (was.map(|r|r.charging),r.charging) {
                (Some(false),Some(true))=>{fx.plug=Some(now);fx.unplug=None;events.push("开始充电");}
                (Some(true),Some(false))=>{fx.unplug=Some(now);fx.plug=None;}
                _=>{}
            }
            if let Some(charging)=r.charging {
                if r.percent==100&&was.is_some_and(|r|r.level<100&&(r.charging||charging)) {
                    fx.full=Some(now);events.push("已充满，可以拔掉了");
                }
                fx.last_charge=Some(ChargeReport{charging,level:r.percent,at:r.observed});
            }
            let old=fx.last_level;
            let old_band=band(fx.band_level);
            if old!=Some((r.source,r.percent)) {
                // 换来源时容忍两个百分点的偏差，百分比仍展示原值。
                let hold=old.is_some_and(|(source,_)|source!=r.source&&fx.band_level.abs_diff(r.percent)<=2);
                if !hold {fx.band_level=r.percent;}
                let new_band=band(fx.band_level);
                if let Some((_,from))=old.filter(|(_,level)|*level!=r.percent) {
                    fx.morph=Some((from,now));fx.morph_from_band=old_band;
                }
                fx.last_level=Some((r.source,r.percent));
                if !charging(device,Some(fx))&&new_band<2&&(old.is_none()||new_band<old_band) {
                    fx.nudge=Some(now);
                    events.push(if new_band==0 {"电量即将耗尽，请尽快充电"} else {"电量偏低"});
                }
            }
            for event in events {self.battery_alert(device,event);}
        }
    }
    /// 电量事件提示：同一台设备的同一件事 10 分钟内只提示一次。
    fn battery_alert(&mut self,device:&Device,event:&'static str) {
        if !self.settings.bluetooth_battery_notifications||!self.module_on(BLUETOOTH_PAGE) {return;}
        let key=(device.id.clone(),event);
        if self.wireless_alerted.get(&key).is_some_and(|at|self.t-at<600.0) {return;}
        self.wireless_alerted.insert(key,self.t);
        let Some(level)=device.battery else {return};
        self.enqueue_alert(crate::extras::Alert{
            source:crate::extras::AlertSource::Internal,title:"蓝牙设备".into(),
            body:format!("{} · {event} · {}",device.name,battery_percent(level,device.reading.as_ref())),full_body:None,page:BLUETOOTH_PAGE,at:self.t,duration:2.6,
            bluetooth:Some((device.kind,true)),meeting:None,unread:None,
            oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        },false);
    }

    /// 常驻候选：优先遵循每台设备的「收起时」开关与排序（兼容旧版自动/自定义模式），最多两台。
    pub(crate) fn wireless_resident(&self)->Vec<Device> {
        if !self.settings.show_bluetooth||!self.module_on(BLUETOOTH_PAGE){return vec![];}
        let custom=self.settings.bluetooth_resident_custom;
        let has_pref_collapsed=self.settings.device_prefs.iter().any(|p|p.collapsed);
        let mut devices:Vec<_>=self.wireless_devices.iter().filter(|d|d.connected&&wireless_resident_eligible(d))
            .filter(|d|{
                if let Some(pref)=self.settings.device_prefs.iter().find(|p|p.id==d.id) {
                    if !pref.read_enabled { return false; }
                    if has_pref_collapsed || custom { return pref.collapsed || self.settings.bluetooth_pinned.contains(&d.id); }
                }
                if custom {self.settings.bluetooth_pinned.contains(&d.id)} else {d.battery.is_some()}
            }).cloned().collect();
        if !self.settings.device_prefs.is_empty() {
            devices.sort_by_key(|d|{
                let ord=self.settings.device_prefs.iter().position(|p|p.id==d.id).unwrap_or(usize::MAX);
                (stale(d), ord, d.battery.unwrap_or(101))
            });
        } else {
            devices.sort_by_key(|d|(stale(d),d.battery.unwrap_or(101)));
        }
        devices.truncate(2);
        devices
    }
    fn resident_value(&self,device:&Device)->bool {
        let fx=self.wireless_fx.get(&device.id);
        device.battery.is_some()&&(self.settings.bluetooth_resident_style==0||charging(device,fx)||low(device,fx))
    }
    fn resident_slot(&self,device:&Device)->f32 {
        if !self.resident_value(device) {return 24.0;}
        let digits=device.battery.map_or(1,|b|b.to_string().len()) as f32;
        let marker=if device.reading.as_ref().is_some_and(|reading|reading.approximate){7.0}else{0.0};
        let bw=if charging(device,self.wireless_fx.get(&device.id)){7.5}else{0.0};
        22.0+bw+digits*5.6+10.0+marker
    }
    /// 常驻条上无线设备一组的宽度（含设备之间 6 的间距）。
    pub(crate) fn wireless_bar_width(&self)->f32 {
        let devices=self.wireless_resident();
        devices.iter().map(|d|self.resident_slot(d)).sum::<f32>()+6.0*devices.len().saturating_sub(1) as f32
    }
    /// 常驻条：磨砂微胶囊 + 发光圆环 + 等宽百分比。
    pub(crate) fn draw_wireless_bar(&mut self,c:&Card,cx:f32,layout:&bar_layout::Layout) {
        let Some(x)=layout.x[bar_layout::BLUETOOTH] else{return;};
        let devices=self.wireless_resident();let total=self.wireless_bar_width().min(layout.widths[bar_layout::BLUETOOTH]+0.5);
        let mut left=cx+x-total/2.0;
        for device in &devices {
            let w=self.resident_slot(device);if left+w>cx+x+total/2.0+0.5 {break;}
            let fx=self.wireless_fx.get(&device.id);
            let col=color(device,fx);
            let chg=charging(device,fx);
            let hit=if c.live {
                Some(c.hit(left-1.0,2.0,w+2.0,26.0,("wireless-resident",&device.id)))
            } else { None };
            let hovered=hit.as_ref().is_some_and(|h|h.hovered());
            let pill_bg=if hovered { Color32::from_white_alpha(28) } else { Color32::from_white_alpha(15) };
            let pill_rim=if chg || low(device,fx) {
                paint::alpha(col, if hovered { 0.72 } else { 0.45 })
            } else {
                Color32::from_white_alpha(if hovered { 48 } else { 28 })
            };
            c.fill(left,5.0,w,20.0,10.0,pill_bg);
            c.stroke(left,5.0,w,20.0,10.0,0.75,pill_rim);

            let spec=RingSpec{r:7.5,w:2.0,icon:8.5,live:false,enter:1.0,hover:hovered,linked:self.wireless_linked(device)};
            let ring_cx=if self.resident_value(device) { left+11.5 } else { left+w*0.5 };
            ring(c,ring_cx,15.0,&spec,device,fx,self.t);
            if self.resident_value(device) {
                reading(c,left+21.5+(w-25.5)*0.5,15.2,9.2,device,fx,self.t,false,1.0,true,false);
            }
            if let Some(h)=hit {
                let tip=format!("{} · {}",device.name,battery_label(device));
                if crate::quota_ui::bar_tooltip(h,tip).clicked(){self.wireless_focus=Some(device.id.clone());self.show_page(BLUETOOTH_PAGE);}
            }
            left+=w+6.0;
        }
    }
    pub(crate) fn draw_wireless_side(&mut self,c:&Card,cx:f32,y:f32) {
        let Some(device)=self.wireless_resident().into_iter().next() else{return;};
        let spec=RingSpec{r:11.0,w:2.2,icon:12.0,live:false,enter:1.0,hover:false,linked:self.wireless_linked(&device)};
        let value=self.resident_value(&device);
        let ring_y=if value {y-6.0} else {y};
        let fx=self.wireless_fx.get(&device.id);
        ring(c,cx,ring_y,&spec,&device,fx,self.t);
        if value {reading(c,cx,y+14.0,8.5,&device,fx,self.t,false,1.0,true,false);}
        let hit=c.hit(cx-17.0,y-18.0,34.0,37.0,"wireless-side");
        if crate::quota_ui::bar_tooltip(hit,device.name.clone()).clicked(){self.wireless_focus=Some(device.id.clone());self.show_page(BLUETOOTH_PAGE);}
    }

    pub(crate) fn page_wireless(&mut self,c:&Card,env:&Env) {
        if self.wireless_enter_at.is_none() {self.wireless_enter_at=Some(self.t);}
        let mut devices:Vec<Device>=self.wireless_devices.iter().filter(|d|{
            self.settings.device_prefs.iter().find(|p|p.id==d.id).map_or(true,|p|p.expanded && p.read_enabled)
        }).cloned().map(|mut d|{
            if let Some(pref)=self.settings.device_prefs.iter().find(|p|p.id==d.id) {
                if !pref.custom_name.trim().is_empty() { d.name=pref.custom_name.clone(); }
            }
            d
        }).collect();
        if !self.settings.device_prefs.is_empty() {
            devices.sort_by_key(|d|(!d.connected, self.settings.device_prefs.iter().position(|p|p.id==d.id).unwrap_or(usize::MAX)));
        } else {
            devices.sort_by_key(|d|!d.connected);
        }
        // 只有一台时直接用 Hero 详情卡
        if devices.len()==1 {self.wireless_detail(c,&devices[0],false);return;}
        if let Some(id)=self.wireless_focus.clone() {
            if let Some(device)=devices.iter().find(|d|d.id==id) {
                self.wireless_detail(c,device,true);
                return;
            }
            self.wireless_focus=None;
        }
        let bpal = crate::theme::IslandSurfacePalette::dark();
        let label_primary = if cfg!(test) { theme::WHITE } else { bpal.text_primary };
        let label_muted = if cfg!(test) { theme::DIM } else { bpal.text_muted };
        let in_merged_battery = self.page == crate::app::BATTERY_PAGE;

        // 顶部统一状态条 (y = 10..30)；合并电池页内避开居中 [ 笔记本电池 | 无线设备 · N ] 切换栏 (x = 122..298)
        let left_x = 34.0_f32;
        let right_x = crate::app::PW - 34.0;
        let body_w = right_x - left_x;
        let low_cnt = devices.iter().filter(|d| d.connected && d.battery.is_some_and(|b| b <= self.settings.device_low_pct)).count();
        let online_cnt = devices.iter().filter(|d| d.connected).count();
        let hdr_y = if in_merged_battery { 11.0 } else { 10.0 };
        let hdr_h = if in_merged_battery { 21.0 } else { 20.0 };
        let hdr_cy = hdr_y + hdr_h * 0.5;
        if in_merged_battery {
            if low_cnt > 0 {
                let badge_txt = format!("⚠ {low_cnt}低电");
                let badge_col = Color32::from_rgb(248, 113, 113);
                let bw = (c.text_w(&badge_txt, 8.0, W::Bold) + 12.0).min(78.0);
                c.fill(left_x, hdr_y, bw, hdr_h, hdr_h * 0.5, paint::alpha(badge_col, 0.16));
                c.stroke(left_x, hdr_y, bw, hdr_h, hdr_h * 0.5, 0.75, paint::alpha(badge_col, 0.55));
                c.centered_text(left_x + bw * 0.5, hdr_cy, &badge_txt, 8.0, W::Bold, badge_col, H::Center);
            }
            let (refresh_r, refresh_b) = paint::capsule(c, right_x - 48.0, hdr_y, 48.0, hdr_h, "wireless-refresh", Color32::from_white_alpha(16), Color32::from_white_alpha(32));
            refresh_b.centered_text(right_x - 24.0, hdr_cy, "↻ 刷新", 8.3, W::Semibold, label_primary, H::Center);
            if refresh_r.on_hover_cursor(eframe::egui::CursorIcon::PointingHand).clicked() {
                crate::bt::request_peripheral_rescan();
            }
        } else {
            c.fill(left_x, hdr_y, 96.0, hdr_h, 10.0, Color32::from_white_alpha(14));
            c.circle(left_x + 10.0, hdr_cy, 2.5, Color32::from_rgb(56, 189, 248));
            c.centered_text(left_x + 17.5, hdr_cy, "无线外设中心", 8.8, W::Bold, label_primary, H::Left);

            let (refresh_r, refresh_b) = paint::capsule(c, right_x - 50.0, hdr_y, 50.0, hdr_h, "wireless-refresh", Color32::from_white_alpha(16), Color32::from_white_alpha(32));
            refresh_b.centered_text(right_x - 25.0, hdr_cy, "↻ 刷新", 8.5, W::Semibold, label_primary, H::Center);
            if refresh_r.on_hover_cursor(eframe::egui::CursorIcon::PointingHand).clicked() {
                crate::bt::request_peripheral_rescan();
            }
            let badge_txt = if low_cnt > 0 { format!("⚠ {low_cnt} 台低电") } else { format!("{online_cnt} 台在线") };
            let badge_col = if low_cnt > 0 { Color32::from_rgb(248, 113, 113) } else { Color32::from_rgb(52, 211, 153) };
            let bw = c.text_w(&badge_txt, 8.2, W::Bold) + 14.0;
            let bx = right_x - 56.0 - bw;
            c.fill(bx, hdr_y, bw, hdr_h, 10.0, paint::alpha(badge_col, 0.16));
            c.stroke(bx, hdr_y, bw, hdr_h, 10.0, 0.75, paint::alpha(badge_col, 0.55));
            c.centered_text(bx + bw * 0.5, hdr_cy, &badge_txt, 8.2, W::Bold, badge_col, H::Center);
        }

        if devices.is_empty() {
            c.fill(left_x, 38.0, body_w, 132.0, 14.0, Color32::from_white_alpha(11));
            c.stroke(left_x, 38.0, body_w, 132.0, 14.0, 0.85, Color32::from_white_alpha(24));
            crate::extras::device_icon(c, DeviceKind::Other, crate::app::PW * 0.5 - 16.0, 52.0, 32.0);
            c.centered_text(crate::app::PW * 0.5, 102.0, if env.bt_ready { "暂未检测到无线外设" } else { "正在扫描蓝牙与 2.4G 外设…" }, 12.2, W::Semibold, label_primary, H::Center);
            c.centered_text(crate::app::PW * 0.5, 121.0, "支持蓝牙与 2.4GHz 接收器（鼠标 / 键盘 / 耳机 / 手柄）", 9.0, W::Regular, label_muted, H::Center);
            let (sr, sb) = paint::capsule(c, crate::app::PW * 0.5 - 58.0, 136.0, 116.0, 22.0, "wireless-empty-scan", paint::alpha(theme::CYAN, 0.22), paint::alpha(theme::CYAN, 0.36));
            sb.stroke(crate::app::PW * 0.5 - 58.0, 136.0, 116.0, 22.0, 11.0, 0.8, paint::alpha(theme::CYAN, 0.65));
            sb.centered_text(crate::app::PW * 0.5, 147.0, "立即扫描 2.4G / 蓝牙", 9.0, W::Semibold, label_primary, H::Center);
            if sr.on_hover_cursor(eframe::egui::CursorIcon::PointingHand).clicked() {
                crate::bt::request_peripheral_rescan();
            }
            return;
        }

        let per_page = 4usize;
        let pages = devices.len().div_ceil(per_page);
        self.wireless_offset = self.wireless_offset.min(pages - 1);
        let shown: Vec<_> = devices.iter().skip(self.wireless_offset * per_page).take(per_page).collect();
        let two_up = shown.len() == 2 && pages == 1;
        let gap_x = 10.0_f32;
        let gap_y = 8.0_f32;
        let card_w = (body_w - gap_x) * 0.5;
        let card_h = if two_up { 126.0 } else { 62.0 };
        let top_y = if two_up { 40.0 } else { 36.0 };

        for (index, device) in shown.iter().enumerate() {
            let col = index % 2;
            let row = index / 2;
            let x = left_x + col as f32 * (card_w + gap_x);
            let y = top_y + row as f32 * (card_h + gap_y);
            let fx = self.wireless_fx.get(&device.id).cloned();
            let linked = self.wireless_linked(device);
            let enter = self.wireless_enter(index);
            let chg = charging(device, fx.as_ref());
            let is_low = low(device, fx.as_ref());
            let d_col = color(device, fx.as_ref());
            let hit = c.hit(x, y, card_w, card_h, ("wireless-device", &device.id))
                .on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
            let hover = hit.hovered();

            let card_bg = if is_low {
                Color32::from_rgba_unmultiplied(239, 68, 68, if hover { 42 } else { 28 })
            } else if hover {
                Color32::from_white_alpha(26)
            } else {
                Color32::from_white_alpha(14)
            };
            let card_rim = if is_low {
                paint::alpha(theme::RED, if hover { 0.85 } else { 0.58 })
            } else if chg {
                paint::alpha(theme::GREEN, if hover { 0.8 } else { 0.5 })
            } else if hover {
                Color32::from_white_alpha(58)
            } else {
                Color32::from_white_alpha(26)
            };
            let cc = if device.connected { c.clone() } else { c.faded(0.48) };
            cc.fill(x, y, card_w, card_h, 12.0, card_bg);
            cc.stroke(x, y, card_w, card_h, 12.0, if is_low || chg { 1.0 } else { 0.8 }, card_rim);

            let (badge_txt, badge_col) = protocol_badge(device);
            if two_up {
                // 宽裕双卡：大环居中偏上 + 名称 + 协议标签 + 读数 + 底部进度条
                let rcx = x + card_w * 0.5;
                ring(&cc, rcx, y + 36.0, &RingSpec { r: 23.0, w: 3.6, icon: 18.0, live: true, enter, hover, linked }, device, fx.as_ref(), self.t);
                let bw_p = cc.text_w(badge_txt, 7.6, W::Bold) + 10.0;
                cc.fill(x + card_w - bw_p - 8.0, y + 8.0, bw_p, 15.0, 7.5, paint::alpha(badge_col, 0.18));
                cc.centered_text(x + card_w - 8.0 - bw_p * 0.5, y + 15.5, badge_txt, 7.6, W::Bold, badge_col, H::Center);
                let fit_n = cc.fit(&device.name, 10.8, W::Bold, card_w - 18.0);
                cc.centered_text(rcx, y + 73.0, &fit_n, 10.8, W::Bold, label_primary, H::Center);
                reading(&cc, rcx, y + 92.0, 15.5, device, fx.as_ref(), self.t, true, enter, true, linked);
                if !device.parts.is_empty() {
                    let parts_s = device.parts.iter().map(|(lb, v, _)| format!("{lb}{}", v.map_or("--".to_owned(), |n| format!("{n}%")))).collect::<Vec<_>>().join(" · ");
                    cc.centered_text(rcx, y + 107.0, &cc.fit(&parts_s, 7.6, W::Regular, card_w - 16.0), 7.6, W::Regular, label_muted, H::Center);
                }
                let bx0 = x + 12.0; let by0 = y + card_h - 11.0; let b_len = card_w - 24.0;
                cc.fill(bx0, by0, b_len, 4.5, 2.25, Color32::from_white_alpha(20));
                if let Some(pct) = device.battery {
                    let ratio = (pct as f32 / 100.0).clamp(0.05, 1.0);
                    cc.fill(bx0, by0, b_len * ratio, 4.5, 2.25, d_col);
                }
            } else {
                // 紧凑 2×2 玻璃卡：左发光环 + 右上名称/百分比 + 协议徽章 + 底部进度条
                ring(&cc, x + 27.0, y + 29.0, &RingSpec { r: 18.5, w: 3.0, icon: 14.5, live: true, enter, hover, linked }, device, fx.as_ref(), self.t);
                let tx = x + 52.0;
                let pct_txt = match device.battery {
                    Some(level) => format!("{}{level}%", if chg { "⚡" } else { "" }),
                    None if linked => if chg { "充电中".to_owned() } else { "在线".to_owned() },
                    None => "···".to_owned(),
                };
                let pct_sz = if device.battery.is_some() { 11.8 } else { 9.2 };
                let pct_w = cc.text_w(&pct_txt, pct_sz, W::Bold);
                cc.centered_text(x + card_w - 10.0, y + 19.0, &pct_txt, pct_sz, W::Bold, if device.battery.is_some() { d_col } else { theme::LINK_SOFT }, H::Right);
                let max_name_w = (card_w - (tx - x) - pct_w - 18.0).max(36.0);
                let fit_n = cc.fit(&device.name, 10.2, W::Bold, max_name_w);
                cc.centered_text(tx, y + 19.0, &fit_n, 10.2, W::Bold, label_primary, H::Left);
                let bw_p = cc.text_w(badge_txt, 7.2, W::Bold) + 8.0;
                cc.fill(tx, y + 30.0, bw_p, 13.5, 6.75, paint::alpha(badge_col, 0.18));
                cc.centered_text(tx + bw_p * 0.5, y + 36.8, badge_txt, 7.2, W::Bold, badge_col, H::Center);
                if !device.parts.is_empty() {
                    let ps = device.parts.iter().map(|(lb, v, _)| format!("{lb}{}", v.map_or("--".to_owned(), |n| format!("{n}")))).collect::<Vec<_>>().join(" ");
                    cc.centered_text(tx + bw_p + 5.0, y + 36.8, &cc.fit(&ps, 7.2, W::Regular, card_w - (tx - x) - bw_p - 12.0), 7.2, W::Regular, label_muted, H::Left);
                }
                let bx0 = tx; let by0 = y + card_h - 11.5; let b_len = card_w - (tx - x) - 10.0;
                cc.fill(bx0, by0, b_len, 4.0, 2.0, Color32::from_white_alpha(20));
                if let Some(pct) = device.battery {
                    let ratio = (pct as f32 / 100.0).clamp(0.05, 1.0);
                    cc.fill(bx0, by0, b_len * ratio, 4.0, 2.0, d_col);
                }
            }
            if hit.clicked() { self.wireless_focus = Some(device.id.clone()); }
        }

        if pages > 1 {
            let py = 171.0_f32;
            let pcx = crate::app::PW * 0.5;
            c.fill(pcx - 42.0, py, 84.0, 18.0, 9.0, Color32::from_white_alpha(14));
            c.stroke(pcx - 42.0, py, 84.0, 18.0, 9.0, 0.7, Color32::from_white_alpha(24));
            c.centered_text(pcx, py + 9.0, &format!("{} / {pages}", self.wireless_offset + 1), 8.8, W::Semibold, label_primary, H::Center);
            for (px, next, glyph) in [(pcx - 30.0, false, "‹"), (pcx + 30.0, true, "›")] {
                c.centered_text(px, py + 8.8, glyph, 13.0, W::Bold, label_primary, H::Center);
                if c.hit(px - 12.0, py - 1.0, 24.0, 20.0, ("wireless-page", next)).clicked() {
                    self.wireless_offset = (self.wireless_offset + if next { 1 } else { pages - 1 }) % pages;
                }
            }
        }
    }

    /// Hero 详情视图：顶部操作条 + 大号发光环卡片 + 进度条 + 状态标签 + 多部件耳机条。
    fn wireless_detail(&mut self,c:&Card,device:&Device,back:bool) {
        let bpal = crate::theme::IslandSurfacePalette::dark();
        let label_primary = if cfg!(test) { theme::WHITE } else { bpal.text_primary };
        let label_muted = if cfg!(test) { theme::DIM } else { bpal.text_muted };
        let in_merged_battery = self.page == crate::app::BATTERY_PAGE;
        let left_x = 34.0_f32;
        let right_x = crate::app::PW - 34.0;
        let body_w = right_x - left_x;
        let (proto_txt, proto_col) = protocol_badge(device);
        let pw = c.text_w(proto_txt, 8.0, W::Bold) + 14.0;

        // 顶部栏 (y = 10..30)；合并电池页内避开居中切换栏 [122..298]
        let hdr_y = if in_merged_battery { 11.0 } else { 10.0 };
        let hdr_h = if in_merged_battery { 21.0 } else { 20.0 };
        let hdr_cy = hdr_y + hdr_h * 0.5;
        let mut hx = left_x;
        if back {
            let bw = if in_merged_battery { 48.0 } else { 50.0 };
            let (bhit, _) = paint::capsule(c, hx, hdr_y, bw, hdr_h, "wireless-back", Color32::from_white_alpha(16), Color32::from_white_alpha(30));
            c.stroke(hx, hdr_y, bw, hdr_h, hdr_h * 0.5, 0.75, Color32::from_white_alpha(28));
            c.centered_text(hx + bw * 0.5, hdr_cy, "‹ 返回", 8.8, W::Semibold, label_primary, H::Center);
            if bhit.on_hover_cursor(eframe::egui::CursorIcon::PointingHand).clicked() {
                self.wireless_focus = None;
            }
            hx += bw + 6.0;
        }
        if !in_merged_battery {
            c.fill(hx, hdr_y, pw, hdr_h, 10.0, paint::alpha(proto_col, 0.16));
            c.stroke(hx, hdr_y, pw, hdr_h, 10.0, 0.75, paint::alpha(proto_col, 0.5));
            c.centered_text(hx + pw * 0.5, hdr_cy, proto_txt, 8.0, W::Bold, proto_col, H::Center);
        }

        let rf_w = if in_merged_battery { 24.0 } else { 26.0 };
        let (rf_r, rf_b) = paint::capsule(c, right_x - rf_w, hdr_y, rf_w, hdr_h, "wireless-detail-refresh", Color32::from_white_alpha(14), Color32::from_white_alpha(30));
        rf_b.centered_text(right_x - rf_w * 0.5, hdr_cy, "↻", 11.0, W::Bold, label_primary, H::Center);
        if rf_r.on_hover_cursor(eframe::egui::CursorIcon::PointingHand).clicked() {
            crate::bt::request_peripheral_rescan();
        }

        if wireless_resident_eligible(device) {
            let automatic = (!self.settings.bluetooth_resident_custom).then(|| self.wireless_resident());
            let selected = automatic.as_ref().map_or_else(
                || self.settings.bluetooth_pinned.contains(&device.id),
                |devices| devices.iter().any(|d| d.id == device.id),
            );
            let on = self.settings.show_bluetooth && selected;
            let tw_p = if in_merged_battery { 48.0 } else { 74.0 };
            let tx = right_x - rf_w - if in_merged_battery { 4.0 } else { 6.0 } - tw_p;
            let pin_hit = c.hit(tx, hdr_y, tw_p, hdr_h, ("wireless-pin", &device.id))
                .on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
            c.fill(tx, hdr_y, tw_p, hdr_h, hdr_h * 0.5, if on { paint::alpha(theme::CYAN, 0.24) } else { Color32::from_white_alpha(14) });
            c.stroke(tx, hdr_y, tw_p, hdr_h, hdr_h * 0.5, 0.75, if on { paint::alpha(theme::CYAN, 0.7) } else { Color32::from_white_alpha(26) });
            c.circle(if on { tx + 11.0 } else { tx + 8.5 }, hdr_cy, if in_merged_battery { 3.2 } else { 3.8 }, if on { theme::CYAN } else { label_muted });
            c.centered_text(
                if in_merged_battery { tx + 31.0 } else { tx + 44.0 },
                hdr_cy,
                if in_merged_battery { "常驻" } else { "常驻胶囊" },
                if in_merged_battery { 8.3 } else { 8.6 },
                W::Semibold,
                if on { label_primary } else { label_muted },
                H::Center,
            );
            if pin_hit.clicked() {
                if let Some(devices) = automatic {
                    self.settings.bluetooth_resident_custom = true;
                    self.settings.bluetooth_pinned.clear();
                    if on {
                        self.settings.bluetooth_pinned.extend(devices.into_iter().map(|d| d.id));
                    }
                }
                if on {
                    self.settings.bluetooth_pinned.retain(|id| id != &device.id);
                } else {
                    self.settings.show_bluetooth = true;
                    if !self.settings.bluetooth_pinned.contains(&device.id) {
                        self.settings.bluetooth_pinned.push(device.id.clone());
                    }
                }
                self.settings.save();
            }
        }

        // 主 Hero 玻璃卡片 (y = 36..176)
        let fx = self.wireless_fx.get(&device.id).cloned();
        let enter = self.wireless_enter(0);
        let linked = self.wireless_linked(device);
        let d_col = color(device, fx.as_ref());
        let is_low = low(device, fx.as_ref());
        c.fill(left_x, 36.0, body_w, 138.0, 14.0, Color32::from_white_alpha(13));
        c.stroke(
            left_x,
            36.0,
            body_w,
            138.0,
            14.0,
            if is_low { 1.1 } else { 0.85 },
            if is_low { paint::alpha(theme::RED, 0.65) } else { Color32::from_white_alpha(26) },
        );
        if in_merged_battery {
            let pbx = right_x - pw - 10.0;
            c.fill(pbx, 44.0, pw, 16.0, 8.0, paint::alpha(proto_col, 0.16));
            c.stroke(pbx, 44.0, pw, 16.0, 8.0, 0.7, paint::alpha(proto_col, 0.5));
            c.centered_text(pbx + pw * 0.5, 52.0, proto_txt, 7.6, W::Bold, proto_col, H::Center);
        }

        let rcx = left_x + 64.0;
        let rcy = 105.0;
        if device.connected {
            c.circle(rcx, rcy, 49.0, paint::alpha(d_col, 0.08));
        }
        ring(c, rcx, rcy, &RingSpec { r: 42.0, w: 5.2, icon: 30.0, live: true, enter, hover: false, linked }, device, fx.as_ref(), self.t);

        let x = left_x + 126.0;
        let info_w = body_w - 142.0;
        let name_w = if in_merged_battery { (info_w - pw - 6.0).max(60.0) } else { info_w };
        c.centered_text(x, 60.0, &c.fit(&device.name, 14.5, W::Bold, name_w), 14.5, W::Bold, label_primary, H::Left);
        if device.kind == DeviceKind::Receiver24G && device.reading.is_none() {
            reading(c, x, 92.0, 23.0, device, None, self.t, true, 1.0, false, true);
            c.text(x, 128.0, RECEIVER_NOTE, 9.8, W::Regular, label_muted, H::Left);
            return;
        }
        reading(c, x, 91.0, if linked { 22.0 } else { 30.0 }, device, fx.as_ref(), self.t, true, enter, false, linked);

        // 圆角进度条
        let bar_y = 115.0;
        c.fill(x, bar_y, info_w, 6.0, 3.0, Color32::from_white_alpha(22));
        if let Some(pct) = device.battery {
            let ratio = (pct as f32 / 100.0).clamp(0.04, 1.0);
            c.fill(x, bar_y, info_w * ratio, 6.0, 3.0, d_col);
        }

        // 状态 chips 或多部件耳机条
        if !device.parts.is_empty() {
            let gap = 6.0;
            let pw3 = (info_w - gap * (device.parts.len() as f32 - 1.0)) / device.parts.len() as f32;
            for (idx, (lb, val, pchg)) in device.parts.iter().enumerate() {
                let px = x + idx as f32 * (pw3 + gap);
                c.fill(px, 130.0, pw3, 28.0, 8.0, Color32::from_white_alpha(15));
                c.stroke(px, 130.0, pw3, 28.0, 8.0, 0.7, Color32::from_white_alpha(24));
                let txt = val.map_or("--".to_owned(), |v| format!("{v}%{}", if *pchg { "⚡" } else { "" }));
                c.centered_text(px + pw3 * 0.5, 138.5, lb, 7.6, W::Regular, label_muted, H::Center);
                c.centered_text(px + pw3 * 0.5, 150.0, &txt, 9.5, W::Bold, label_primary, H::Center);
            }
        } else {
            let mut mx = x;
            let cy_chip = 141.0;
            if charge_state(device, fx.as_ref()) == Some(true) {
                let ct = "⚡ 充电中";
                let cw = c.text_w(ct, 8.6, W::Semibold) + 12.0;
                c.fill(mx, cy_chip - 9.0, cw, 18.0, 9.0, paint::alpha(d_col, 0.18));
                c.centered_text(mx + cw * 0.5, cy_chip, ct, 8.6, W::Semibold, d_col, H::Center);
                mx += cw + 6.0;
            }
            let src_s = device.reading.as_ref().map_or(if linked { NO_BATTERY_NOTE } else { "正在读取电量" }, |r| r.source.label());
            let sw = c.text_w(src_s, 8.6, W::Regular) + 12.0;
            c.fill(mx, cy_chip - 9.0, sw, 18.0, 9.0, Color32::from_white_alpha(14));
            c.centered_text(mx + sw * 0.5, cy_chip, src_s, 8.6, W::Regular, label_muted, H::Center);
            mx += sw + 6.0;
            if let Some(ago) = reading_age(device) {
                if mx + 44.0 < left_x + body_w - 8.0 {
                    c.centered_text(mx, cy_chip, &ago, 8.6, W::Regular, label_muted, H::Left);
                }
            }
        }
    }
}

impl App {
    /// 无线设备设置中的常驻样式与设备选择。
    #[allow(dead_code)]
    pub(crate) fn wireless_resident_settings(&mut self,ui:&mut eframe::egui::Ui) {
        use crate::extras::{settings_control_row_right,settings_segmented,settings_status};
        let mut style=self.settings.bluetooth_resident_style;
        settings_control_row_right(ui,"常驻样式",|ui|{
            settings_segmented(ui,&mut style,&[(0,"环 + 数字"),(1,"只显示环")],76.0);
        });
        self.settings.bluetooth_resident_style=style;
        ui.separator();
        let mut custom=self.settings.bluetooth_resident_custom;
        settings_control_row_right(ui,"常驻设备",|ui|{
            settings_segmented(ui,&mut custom,&[(false,"自动"),(true,"自定义")],62.0);
        });
        self.settings.bluetooth_resident_custom=custom;
        if custom {
            let mut devices=self.wireless_devices.iter().filter(|d|wireless_resident_eligible(d)).peekable();
            if devices.peek().is_none() {settings_status(ui,"连接可常驻的无线设备后可以在这里勾选",false);}
            for device in devices {
                let mut on=self.settings.bluetooth_pinned.contains(&device.id);
                let label=format!("{} · {}",device.name,battery_label(device));
                if crate::extras::fluent_chip_toggle(ui, &mut on, &label) {
                    if on {self.settings.bluetooth_pinned.push(device.id.clone());} else {self.settings.bluetooth_pinned.retain(|id|id!=&device.id);}
                }
            }
        }
    }
}


// ──────────────────────────────────────────────────────────────────────────────
// BrimDeck 风格设备设置页（图 1 完整复刻 + 灵屿适配）
// ──────────────────────────────────────────────────────────────────────────────

const BRIM_DEFAULT_THEME: [u8; 3] = [255, 255, 255];
const BRIM_DEFAULT_CHARGE: [u8; 3] = [106, 216, 140];
const BRIM_DEFAULT_WARNING: [u8; 3] = [226, 188, 115];
const BRIM_DEFAULT_CRITICAL: [u8; 3] = [227, 120, 124];

const BRIM_SWATCH_PRESETS: &[[u8; 3]] = &[
    [255, 255, 255],
    [106, 216, 140],
    [52, 211, 153],
    [96, 165, 250],
    [129, 140, 248],
    [192, 132, 252],
    [226, 188, 115],
    [251, 146, 60],
    [227, 120, 124],
    [244, 114, 182],
];

fn device_kind_to_u8(kind: DeviceKind) -> u8 {
    match kind {
        DeviceKind::Headphones => 1,
        DeviceKind::Earbuds | DeviceKind::EarbudsStem | DeviceKind::EarbudsStemTips | DeviceKind::OpenEar | DeviceKind::Bone => 2,
        DeviceKind::Keyboard => 3,
        DeviceKind::Mouse => 4,
        DeviceKind::Gamepad | DeviceKind::JoyCon => 5,
        DeviceKind::Speaker => 6,
        DeviceKind::Receiver24G => 7,
        DeviceKind::Pen | DeviceKind::Trackpad => 8,
        DeviceKind::Phone | DeviceKind::Tablet | DeviceKind::Watch | DeviceKind::Band => 9,
        _ => 0,
    }
}

fn device_kind_from_u8(code: u8) -> DeviceKind {
    match code {
        1 => DeviceKind::Headphones,
        2 => DeviceKind::EarbudsStem,
        3 => DeviceKind::Keyboard,
        4 => DeviceKind::Mouse,
        5 => DeviceKind::Gamepad,
        6 => DeviceKind::Speaker,
        7 => DeviceKind::Receiver24G,
        8 => DeviceKind::Pen,
        9 => DeviceKind::Watch,
        _ => DeviceKind::Other,
    }
}

fn device_kind_cn(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Headphones => "头戴耳机",
        DeviceKind::Earbuds | DeviceKind::EarbudsStem | DeviceKind::EarbudsStemTips => "入耳耳机",
        DeviceKind::OpenEar | DeviceKind::Bone => "开放耳机",
        DeviceKind::HearingAid => "助听器",
        DeviceKind::Speaker => "音箱",
        DeviceKind::Mic => "麦克风",
        DeviceKind::Keyboard => "键盘",
        DeviceKind::Mouse => "鼠标",
        DeviceKind::Trackpad => "触控板",
        DeviceKind::Pen => "手写笔",
        DeviceKind::Presenter | DeviceKind::Remote => "遥控器",
        DeviceKind::Gamepad | DeviceKind::JoyCon => "手柄",
        DeviceKind::Phone => "手机",
        DeviceKind::Tablet => "平板",
        DeviceKind::Watch => "手表",
        DeviceKind::Band => "手环",
        DeviceKind::Health => "健康设备",
        DeviceKind::Receiver24G => "2.4G 接收器",
        DeviceKind::Other => "设备",
    }
}

fn device_source_short_cn(source: BatterySource) -> &'static str {
    match source {
        BatterySource::Hid => "HID 电量",
        BatterySource::UsbReceiver => "2.4G 接收器",
        BatterySource::Windows | BatterySource::Gatt | BatterySource::AppleAdvert => "蓝牙",
        BatterySource::Gaming => "手柄",
        BatterySource::PhoneLink => "手机连接",
    }
}

fn is_hid_or_24g_device(d: &Device) -> bool {
    d.id.starts_with("VOLTIDE_")
        || matches!(d.kind, DeviceKind::Receiver24G)
        || d.reading
            .as_ref()
            .is_some_and(|r| matches!(r.source, BatterySource::Hid | BatterySource::UsbReceiver))
}

fn draw_help_badge_i(ui: &mut eframe::egui::Ui, tip: &str) {
    let (rect, resp) = ui.allocate_exact_size(eframe::egui::vec2(14.0, 14.0), eframe::egui::Sense::hover());
    let c = rect.center();
    let stroke_col = if resp.hovered() {
        Color32::from_gray(215)
    } else {
        Color32::from_gray(135)
    };
    ui.painter().circle_stroke(c, 5.8, eframe::egui::Stroke::new(1.1_f32, stroke_col));
    ui.painter().text(
        c + eframe::egui::vec2(0.0, 0.2),
        eframe::egui::Align2::CENTER_CENTER,
        "i",
        eframe::egui::FontId::proportional(9.0),
        stroke_col,
    );
    resp.on_hover_text(tip);
}

fn draw_drag_grip_6dots(ui: &mut eframe::egui::Ui) -> eframe::egui::Response {
    let (rect, resp) = ui.allocate_exact_size(eframe::egui::vec2(16.0, 24.0), eframe::egui::Sense::click_and_drag());
    let col = if resp.hovered() || resp.dragged() {
        Color32::from_gray(205)
    } else {
        Color32::from_gray(110)
    };
    let c = rect.center();
    for dy in [-5.0_f32, 0.0, 5.0] {
        for dx in [-2.4_f32, 2.4] {
            ui.painter().circle_filled(c + eframe::egui::vec2(dx, dy), 1.15, col);
        }
    }
    resp.on_hover_cursor(eframe::egui::CursorIcon::Grab)
}

fn draw_brim_device_ring(
    ui: &mut eframe::egui::Ui,
    kind: DeviceKind,
    percent: Option<u8>,
    ring_col: Color32,
    dimmed: bool,
) {
    let (rect, _) = ui.allocate_exact_size(eframe::egui::vec2(34.0, 34.0), eframe::egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let r = 14.0_f32;
    let stroke_w = 2.8_f32;
    let track = if dimmed {
        Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 34)
    };
    p.circle_stroke(c, r, eframe::egui::Stroke::new(stroke_w, track));

    if let Some(pct) = percent {
        let frac = (pct.min(100) as f32) / 100.0;
        let segs = ((frac * 40.0).ceil() as usize).max(2);
        let a0 = -PI / 2.0;
        let span = TAU * frac;
        let col = if dimmed {
            Color32::from_rgba_unmultiplied(ring_col.r(), ring_col.g(), ring_col.b(), 140)
        } else {
            ring_col
        };
        if frac > 0.01 {
            let pts: Vec<eframe::egui::Pos2> = (0..=segs)
                .map(|i| {
                    let a = a0 + span * (i as f32 / segs as f32);
                    eframe::egui::pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            p.add(eframe::egui::Shape::line(pts, eframe::egui::Stroke::new(stroke_w, col)));
            let p_start = eframe::egui::pos2(c.x + r * a0.cos(), c.y + r * a0.sin());
            let p_end = eframe::egui::pos2(c.x + r * (a0 + span).cos(), c.y + r * (a0 + span).sin());
            p.circle_filled(p_start, stroke_w * 0.5, col);
            p.circle_filled(p_end, stroke_w * 0.5, col);
        }
    }

    // 居中极简矢量设备图标（贴合 BrimDeck DeviceGlyphs）
    let ink = if dimmed || percent.is_none() {
        Color32::from_gray(150)
    } else {
        Color32::from_gray(238)
    };
    match kind {
        DeviceKind::Mouse => {
            let body = eframe::egui::Rect::from_center_size(c, eframe::egui::vec2(8.6, 12.6));
            p.rect_filled(body, 4.3, ink);
            p.line_segment(
                [eframe::egui::pos2(c.x, c.y - 4.2), eframe::egui::pos2(c.x, c.y - 1.2)],
                eframe::egui::Stroke::new(1.3_f32, Color32::from_gray(32)),
            );
        }
        DeviceKind::Earbuds | DeviceKind::EarbudsStem | DeviceKind::EarbudsStemTips | DeviceKind::OpenEar | DeviceKind::Bone => {
            // 左右入耳耳机（双圆头 + 细柄）
            p.circle_filled(eframe::egui::pos2(c.x - 3.2, c.y - 2.2), 2.5, ink);
            p.rect_filled(
                eframe::egui::Rect::from_min_size(eframe::egui::pos2(c.x - 2.3, c.y - 0.5), eframe::egui::vec2(1.7, 5.8)),
                0.8,
                ink,
            );
            p.circle_filled(eframe::egui::pos2(c.x + 3.2, c.y - 2.2), 2.5, ink);
            p.rect_filled(
                eframe::egui::Rect::from_min_size(eframe::egui::pos2(c.x + 0.6, c.y - 0.5), eframe::egui::vec2(1.7, 5.8)),
                0.8,
                ink,
            );
        }
        DeviceKind::Headphones => {
            let pts: Vec<eframe::egui::Pos2> = (0..=14)
                .map(|i| {
                    let a = PI + PI * (i as f32 / 14.0);
                    eframe::egui::pos2(c.x + 5.2 * a.cos(), c.y + 0.5 + 5.2 * a.sin())
                })
                .collect();
            p.add(eframe::egui::Shape::line(pts, eframe::egui::Stroke::new(1.5_f32, ink)));
            p.rect_filled(
                eframe::egui::Rect::from_center_size(eframe::egui::pos2(c.x - 4.8, c.y + 2.4), eframe::egui::vec2(2.6, 5.2)),
                1.2,
                ink,
            );
            p.rect_filled(
                eframe::egui::Rect::from_center_size(eframe::egui::pos2(c.x + 4.8, c.y + 2.4), eframe::egui::vec2(2.6, 5.2)),
                1.2,
                ink,
            );
        }
        DeviceKind::Keyboard => {
            let body = eframe::egui::Rect::from_center_size(c, eframe::egui::vec2(13.0, 8.4));
            p.rect_stroke(body, 2.0, eframe::egui::Stroke::new(1.3_f32, ink), eframe::egui::StrokeKind::Middle);
            for dx in [-3.6_f32, -1.2, 1.2, 3.6] {
                p.circle_filled(eframe::egui::pos2(c.x + dx, c.y - 1.3), 0.9, ink);
            }
            p.line_segment(
                [eframe::egui::pos2(c.x - 3.2, c.y + 1.8), eframe::egui::pos2(c.x + 3.2, c.y + 1.8)],
                eframe::egui::Stroke::new(1.3_f32, ink),
            );
        }
        DeviceKind::Gamepad | DeviceKind::JoyCon => {
            let body = eframe::egui::Rect::from_center_size(c, eframe::egui::vec2(13.0, 8.2));
            p.rect_stroke(body, 3.6, eframe::egui::Stroke::new(1.3_f32, ink), eframe::egui::StrokeKind::Middle);
            p.circle_filled(eframe::egui::pos2(c.x - 3.2, c.y), 1.3, ink);
            p.circle_filled(eframe::egui::pos2(c.x + 3.0, c.y - 1.1), 1.0, ink);
            p.circle_filled(eframe::egui::pos2(c.x + 3.0, c.y + 1.3), 1.0, ink);
        }
        _ => {
            let body = eframe::egui::Rect::from_center_size(c, eframe::egui::vec2(9.0, 11.0));
            p.rect_stroke(body, 2.5, eframe::egui::Stroke::new(1.3_f32, ink), eframe::egui::StrokeKind::Middle);
            p.circle_filled(c, 1.5, ink);
        }
    }
}

fn draw_brim_color_swatch(
    ui: &mut eframe::egui::Ui,
    id_salt: (&str, &str),
    current: &mut Option<[u8; 3]>,
    default_rgb: [u8; 3],
    label: &str,
) -> bool {
    let mut changed = false;
    let rgb = current.unwrap_or(default_rgb);
    let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let popup_id = ui.make_persistent_id(id_salt);
    let open_key = eframe::egui::Id::new("brim_swatch_open_popup");
    let ctx = ui.ctx().clone();
    let mut is_open = ctx.data(|d| d.get_temp::<Option<eframe::egui::Id>>(open_key)).flatten() == Some(popup_id);
    let (rect, resp) = ui.allocate_exact_size(eframe::egui::vec2(26.0, 26.0), eframe::egui::Sense::click());
    let c = rect.center();
    let ring_stroke = if resp.hovered() || is_open {
        Color32::from_gray(195)
    } else {
        Color32::from_gray(100)
    };
    ui.painter().circle_stroke(c, 11.5, eframe::egui::Stroke::new(1.2_f32, ring_stroke));
    ui.painter().circle_filled(c, 8.4, fill);
    let resp = resp
        .on_hover_text(crate::locale::tx(&format!("{label}颜色（点击修改）")))
        .on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
    if resp.clicked() {
        is_open = !is_open;
        ctx.data_mut(|d| d.insert_temp(open_key, if is_open { Some(popup_id) } else { None }));
    }
    if is_open {
        let mut close_now = false;
        let dark = ui.visuals().dark_mode;
        let bg = if dark { Color32::from_rgb(36, 38, 44) } else { Color32::from_rgb(252, 252, 254) };
        let border = if dark { Color32::from_gray(68) } else { Color32::from_gray(205) };
        let screen = ctx.screen_rect();
        let px = (rect.left() - 60.0).clamp(screen.left() + 8.0, (screen.right() - 172.0).max(screen.left() + 8.0));
        let py = (rect.bottom() + 6.0).min((screen.bottom() - 120.0).max(screen.top() + 8.0));
        let area_resp = eframe::egui::Area::new(popup_id)
            .order(eframe::egui::Order::Foreground)
            .fixed_pos(eframe::egui::pos2(px, py))
            .movable(false)
            .show(&ctx, |ui| {
                eframe::egui::Frame::NONE
                    .fill(bg)
                    .stroke(eframe::egui::Stroke::new(1.0_f32, border))
                    .corner_radius(eframe::egui::CornerRadius::same(8))
                    .inner_margin(eframe::egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(148.0);
                        ui.label(eframe::egui::RichText::new(crate::locale::tx(&format!("{label}颜色"))).size(11.5).color(Color32::from_gray(175)));
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = eframe::egui::vec2(6.0, 6.0);
                            for &preset in BRIM_SWATCH_PRESETS {
                                let (sr, sresp) = ui.allocate_exact_size(eframe::egui::vec2(22.0, 22.0), eframe::egui::Sense::click());
                                let sc = sr.center();
                                if rgb == preset {
                                    ui.painter().circle_stroke(sc, 10.0, eframe::egui::Stroke::new(1.6_f32, Color32::WHITE));
                                }
                                ui.painter().circle_filled(sc, 7.5, Color32::from_rgb(preset[0], preset[1], preset[2]));
                                if sresp.on_hover_cursor(eframe::egui::CursorIcon::PointingHand).clicked() {
                                    *current = if preset == default_rgb { None } else { Some(preset) };
                                    changed = true;
                                    close_now = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        if ui.small_button(crate::locale::tx("恢复默认")).clicked() {
                            if current.is_some() {
                                *current = None;
                                changed = true;
                            }
                            close_now = true;
                        }
                    });
            });
        let clicked_outside = !resp.clicked()
            && ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|pos| !area_resp.response.rect.contains(pos) && !rect.contains(pos))
            });
        if close_now || clicked_outside || ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape)) {
            ctx.data_mut(|d| d.insert_temp(open_key, Option::<eframe::egui::Id>::None));
        }
    }
    changed
}

impl App {
    /// 同步已连接设备到 `settings.device_prefs`（保留用户已配置的排序、重命名与配色）。
    fn sync_brim_device_prefs(&mut self) {
        let mut live_ids: Vec<String> = Vec::new();
        for d in &self.wireless_devices {
            live_ids.push(d.id.clone());
            if let Some(pref) = self.settings.device_prefs.iter_mut().find(|p| p.id == d.id) {
                if !d.name.is_empty() {
                    pref.name = d.name.clone();
                }
                pref.kind = device_kind_to_u8(d.kind);
                if is_hid_or_24g_device(d) {
                    pref.is_hid = true;
                }
            } else {
                let pinned = self.settings.bluetooth_pinned.contains(&d.id);
                self.settings.device_prefs.push(crate::model::DevicePref {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    custom_name: String::new(),
                    kind: device_kind_to_u8(d.kind),
                    is_hid: is_hid_or_24g_device(d),
                    theme_color: None,
                    charge_color: None,
                    warning_color: None,
                    critical_color: None,
                    collapsed: pinned,
                    expanded: true,
                    read_enabled: true,
                });
            }
        }
        let _ = live_ids;
    }

    /// BrimDeck 风格「设备」设置页主视图（对应图 1），适配灵屿的电量阈值、提示与每设备管理。
    pub(crate) fn brim_devices_settings_page(&mut self, ui: &mut eframe::egui::Ui) {
        use crate::extras::{react_bits_combo, settings_card, switch, twinkle_card_break};
        use eframe::egui::{self, RichText, Vec2};

        self.sync_brim_device_prefs();

        let text_primary = if ui.visuals().dark_mode {
            Color32::from_gray(242)
        } else {
            Color32::from_gray(24)
        };
        let text_secondary = if ui.visuals().dark_mode {
            Color32::from_gray(152)
        } else {
            Color32::from_gray(104)
        };
        let mut dirty = false;

        // ── 1. 显示数字 ─────────────────────────────────────────────────────
        settings_card(ui, |ui| {
            let mut show_digits = self.settings.bluetooth_resident_style == 0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::locale::tx("显示数字")).size(14.5).strong().color(text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if switch(ui, &mut show_digits) {
                        self.settings.bluetooth_resident_style = if show_digits { 0 } else { 1 };
                        dirty = true;
                    }
                });
            });
        });

        // ── 2. 电量阈值 + 电量时间估计 ──────────────────────────────────────
        ui.add_space(6.0);
        ui.label(RichText::new(crate::locale::tx("电量阈值")).size(12.0).color(text_secondary));
        ui.add_space(4.0);
        settings_card(ui, |ui| {
            // 预警阈值
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::locale::tx("预警阈值")).size(14.0).strong().color(text_primary))
                    .on_hover_text(crate::locale::tx("设备电量低于此比例时，电量环变为预警色（默认 25%）。"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let low = self.settings.device_low_pct;
                    let warn_opts: Vec<(u8, String)> = [20u8, 25, 30, 35, 40, 50]
                        .into_iter()
                        .filter(|&v| v > low)
                        .map(|v| (v, format!("{v}%")))
                        .collect();
                    if self.settings.device_warning_pct <= low {
                        self.settings.device_warning_pct = warn_opts.first().map_or(25, |o| o.0);
                        dirty = true;
                    }
                    let mut val = self.settings.device_warning_pct;
                    let cur_lbl = format!("{val}%");
                    if react_bits_combo(ui, "brim-dev-warn-pct", &cur_lbl, 118.0, &mut val, &warn_opts).changed() {
                        self.settings.device_warning_pct = val;
                        dirty = true;
                    }
                });
            });

            twinkle_card_break(ui);

            // 告警阈值
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::locale::tx("告警阈值")).size(14.0).strong().color(text_primary))
                    .on_hover_text(crate::locale::tx("设备电量低于此比例时，电量环变为告警色并触发低电提醒（默认 15%）。"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let low_opts: [(u8, &str); 5] = [(5, "5%"), (10, "10%"), (15, "15%"), (20, "20%"), (25, "25%")];
                    let mut val = self.settings.device_low_pct;
                    let cur_lbl = format!("{val}%");
                    if react_bits_combo(ui, "brim-dev-low-pct", &cur_lbl, 118.0, &mut val, &low_opts).changed() {
                        self.settings.device_low_pct = val;
                        if self.settings.device_warning_pct <= val {
                            self.settings.device_warning_pct = (val + 5).min(50);
                        }
                        dirty = true;
                    }
                });
            });

            twinkle_card_break(ui);

            // 电量时间估计 + 清除历史读数
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::locale::tx("电量时间估计")).size(14.0).strong().color(text_primary))
                    .on_hover_text(crate::locale::tx("根据历史电量变化曲线估算设备剩余续航或充满时间。"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if switch(ui, &mut self.settings.device_battery_estimates) {
                        dirty = true;
                    }
                    ui.add_space(10.0);
                    let clear_btn = ui.add(
                        egui::Button::new(RichText::new(crate::locale::tx("清除历史读数")).size(12.0).color(text_secondary))
                            .frame(false),
                    );
                    if clear_btn.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.wireless_fx.clear();
                        self.wireless_alerted.clear();
                    }
                });
            });
        });

        // ── 3. 提示 ─────────────────────────────────────────────────────────
        ui.add_space(6.0);
        ui.label(RichText::new(crate::locale::tx("提示")).size(12.0).color(text_secondary));
        ui.add_space(4.0);
        settings_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::locale::tx("设备接入时提示")).size(14.0).strong().color(text_primary))
                    .on_hover_text(crate::locale::tx("蓝牙或 2.4GHz 无线外设连接/断开时在灵动岛弹出提示。"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if switch(ui, &mut self.settings.bluetooth_notifications) {
                        dirty = true;
                    }
                });
            });
            twinkle_card_break(ui);
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::locale::tx("电量提示")).size(14.0).strong().color(text_primary))
                    .on_hover_text(crate::locale::tx("外设开始充电、充满或电量跌破阈值时在灵动岛提醒。"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if switch(ui, &mut self.settings.bluetooth_battery_notifications) {
                        dirty = true;
                    }
                });
            });
        });

        // ── 4. 设备列表表格（图 1 完整列布局） ──────────────────────────────
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::locale::tx("设备")).size(12.0).color(text_secondary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(crate::locale::tx("↻ 重新扫描 2.4G / 蓝牙"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    crate::bt::request_peripheral_rescan();
                }
            });
        });
        ui.add_space(4.0);

        const COL_SWATCH: f32 = 44.0;
        const COL_TOGGLE: f32 = 52.0;
        const COL_GAP: f32 = 6.0;

        fn cell_center(ui: &mut egui::Ui, w: f32, h: f32, add: impl FnOnce(&mut egui::Ui)) {
            ui.allocate_ui_with_layout(
                Vec2::new(w, h),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.set_min_size(Vec2::new(w, h));
                    ui.set_max_size(Vec2::new(w, h));
                    add(ui);
                },
            );
        }

        let live_snapshot = self.wireless_devices.clone();
        let edit_id_key = egui::Id::new("brim_dev_renaming_id");
        let mut renaming_id = ui.data(|d| d.get_temp::<String>(edit_id_key));
        let mut swap_move: Option<(usize, usize)> = None;
        let mut forget_idx: Option<usize> = None;

        settings_card(ui, |ui| {
            // 表头
            ui.horizontal(|ui| {
                ui.add_space(62.0);
                ui.label(RichText::new(crate::locale::tx("名称")).size(11.5).color(text_secondary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = COL_GAP;
                    cell_center(ui, COL_TOGGLE, 22.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            ui.label(RichText::new(crate::locale::tx("读取")).size(11.5).color(text_secondary));
                            draw_help_badge_i(ui, "仅针对需主动通信读取电量的 USB / 2.4GHz HID 设备；关闭后停止轮询该设备。");
                        });
                    });
                    cell_center(ui, COL_TOGGLE, 22.0, |ui| {
                        ui.label(RichText::new(crate::locale::tx("展开页")).size(11.5).color(text_secondary));
                    });
                    cell_center(ui, COL_TOGGLE, 22.0, |ui| {
                        ui.label(RichText::new(crate::locale::tx("收起时")).size(11.5).color(text_secondary));
                    });
                    cell_center(ui, COL_SWATCH, 22.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.label(RichText::new(crate::locale::tx("告警")).size(11.5).color(text_secondary));
                            draw_help_badge_i(ui, "电量低于告警阈值时电量环显示的颜色。");
                        });
                    });
                    cell_center(ui, COL_SWATCH, 22.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.label(RichText::new(crate::locale::tx("预警")).size(11.5).color(text_secondary));
                            draw_help_badge_i(ui, "电量低于预警阈值时电量环显示的颜色。");
                        });
                    });
                    cell_center(ui, COL_SWATCH, 22.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.label(RichText::new(crate::locale::tx("充电")).size(11.5).color(text_secondary));
                            draw_help_badge_i(ui, "设备充电中时电量环显示的颜色。");
                        });
                    });
                    cell_center(ui, COL_SWATCH, 22.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.label(RichText::new(crate::locale::tx("主题")).size(11.5).color(text_secondary));
                            draw_help_badge_i(ui, "电量正常时电量环的主色。");
                        });
                    });
                });
            });

            if self.settings.device_prefs.is_empty() {
                twinkle_card_break(ui);
                ui.vertical_centered(|ui| {
                    ui.add_space(16.0);
                    ui.label(RichText::new(crate::locale::tx("还没有检测到无线设备")).size(13.0).color(text_secondary));
                    ui.add_space(4.0);
                    ui.label(RichText::new(crate::locale::tx("连接蓝牙设备或插入 2.4GHz 接收器后会自动出现在这里")).size(11.5).color(Color32::from_gray(120)));
                    ui.add_space(16.0);
                });
            } else {
                let total_rows = self.settings.device_prefs.len();
                let show_bt_bar = self.settings.show_bluetooth;
                let warn_pct = self.settings.device_warning_pct;
                let low_pct = self.settings.device_low_pct;

                let online_24g_names: std::collections::HashSet<(String, u8)> = live_snapshot
                    .iter()
                    .filter(|d| !d.id.starts_with("mac:") && d.connected)
                    .map(|d| (d.name.trim().to_ascii_lowercase(), device_kind_to_u8(d.kind)))
                    .collect();

                for idx in 0..total_rows {
                    let pref_ro = &self.settings.device_prefs[idx];
                    let is_dup_offline_bt = pref_ro.id.starts_with("mac:")
                        && live_snapshot.iter().all(|d| d.id != pref_ro.id || !d.connected)
                        && online_24g_names.contains(&(pref_ro.name.trim().to_ascii_lowercase(), pref_ro.kind));
                    if is_dup_offline_bt {
                        continue;
                    }
                    twinkle_card_break(ui);
                    let pref = &mut self.settings.device_prefs[idx];
                    let live = live_snapshot.iter().find(|d| d.id == pref.id);
                    let online = live.is_some_and(|d| d.connected);
                    let kind = live.map_or_else(|| device_kind_from_u8(pref.kind), |d| d.kind);
                    let pct = live.and_then(|d| d.battery);
                    let is_chg = live
                        .and_then(|d| d.reading.as_ref().and_then(|r| r.charging))
                        .unwrap_or(false);
                    let ring_rgb = if is_chg {
                        pref.charge_color.unwrap_or(BRIM_DEFAULT_CHARGE)
                    } else if let Some(p) = pct {
                        if p <= low_pct {
                            pref.critical_color.unwrap_or(BRIM_DEFAULT_CRITICAL)
                        } else if p <= warn_pct {
                            pref.warning_color.unwrap_or(BRIM_DEFAULT_WARNING)
                        } else {
                            pref.theme_color.unwrap_or(BRIM_DEFAULT_THEME)
                        }
                    } else {
                        pref.theme_color.unwrap_or(BRIM_DEFAULT_THEME)
                    };
                    let ring_col = Color32::from_rgb(ring_rgb[0], ring_rgb[1], ring_rgb[2]);
                    let display_name = if pref.custom_name.trim().is_empty() {
                        if pref.name.is_empty() { pref.id.clone() } else { pref.name.clone() }
                    } else {
                        pref.custom_name.clone()
                    };
                    let subtitle = if let Some(d) = live {
                        let src_s = d
                            .reading
                            .as_ref()
                            .map(|r| device_source_short_cn(r.source))
                            .unwrap_or(if pref.is_hid { "HID 电量" } else { "蓝牙" });
                        let pct_s = if !pref.read_enabled {
                            "已关闭读取".to_owned()
                        } else if let Some(b) = d.battery {
                            if is_chg { format!("{b}% · 充电中") } else { format!("{b}%") }
                        } else {
                            "未报告电量".to_owned()
                        };
                        format!("{} · {} · {}", device_kind_cn(kind), src_s, pct_s)
                    } else {
                        format!("{} · 已断开", device_kind_cn(kind))
                    };
                    let show_read_switch = pref.is_hid || live.is_some_and(is_hid_or_24g_device);
                    let row_id = pref.id.clone();

                    ui.horizontal(|ui| {
                        // 1. 拖拽排序把手（支持上下拖动调整顺序）
                        let grip = draw_drag_grip_6dots(ui);
                        if grip.dragged() {
                            let dy = grip.drag_delta().y;
                            if dy < -14.0 && idx > 0 {
                                swap_move = Some((idx, idx - 1));
                            } else if dy > 14.0 && idx + 1 < total_rows {
                                swap_move = Some((idx, idx + 1));
                            }
                        }
                        if grip.clicked() && idx > 0 {
                            swap_move = Some((idx, idx - 1));
                        }

                        // 2. 32×32 圆形电量环 + 设备图标
                        draw_brim_device_ring(ui, kind, pct, ring_col, !online);
                        ui.add_space(4.0);

                        // 3. 设备名称（单击可重命名）+ 详情副标题
                        let is_renaming = renaming_id.as_deref() == Some(row_id.as_str());
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if is_renaming {
                                if pref.custom_name.is_empty() {
                                    pref.custom_name = display_name.clone();
                                }
                                let edit = ui.add(
                                    egui::TextEdit::singleline(&mut pref.custom_name)
                                        .desired_width(148.0)
                                        .font(egui::FontId::proportional(13.0)),
                                );
                                if edit.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    if pref.custom_name.trim() == pref.name.trim() {
                                        pref.custom_name.clear();
                                    }
                                    renaming_id = None;
                                    dirty = true;
                                }
                            } else {
                                let name_col = if online { text_primary } else { text_secondary };
                                let title_resp = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(&display_name)
                                                .size(13.5)
                                                .strong()
                                                .color(name_col),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::Text)
                                    .on_hover_text(crate::locale::tx("单击重命名设备"));
                                if title_resp.clicked() {
                                    renaming_id = Some(row_id.clone());
                                }
                            }
                            ui.label(RichText::new(&subtitle).size(11.5).color(text_secondary));
                        });

                        // 4. 右对齐列：读取 / 展开页 / 收起时 / 4 色盘 / 忘记按钮
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = COL_GAP;

                            // 读取（仅 HID / 2.4GHz 设备显示）
                            cell_center(ui, COL_TOGGLE, 36.0, |ui| {
                                if show_read_switch {
                                    if switch(ui, &mut pref.read_enabled) {
                                        dirty = true;
                                    }
                                }
                            });

                            // 展开页
                            cell_center(ui, COL_TOGGLE, 36.0, |ui| {
                                if switch(ui, &mut pref.expanded) {
                                    dirty = true;
                                }
                            });

                            // 收起时
                            cell_center(ui, COL_TOGGLE, 36.0, |ui| {
                                ui.add_enabled_ui(show_bt_bar, |ui| {
                                    if switch(ui, &mut pref.collapsed) {
                                        dirty = true;
                                    }
                                });
                            });

                            // 告警色
                            cell_center(ui, COL_SWATCH, 36.0, |ui| {
                                if draw_brim_color_swatch(
                                    ui,
                                    ("brim-sw-crit", row_id.as_str()),
                                    &mut pref.critical_color,
                                    BRIM_DEFAULT_CRITICAL,
                                    "告警",
                                ) {
                                    dirty = true;
                                }
                            });

                            // 预警色
                            cell_center(ui, COL_SWATCH, 36.0, |ui| {
                                if draw_brim_color_swatch(
                                    ui,
                                    ("brim-sw-warn", row_id.as_str()),
                                    &mut pref.warning_color,
                                    BRIM_DEFAULT_WARNING,
                                    "预警",
                                ) {
                                    dirty = true;
                                }
                            });

                            // 充电色
                            cell_center(ui, COL_SWATCH, 36.0, |ui| {
                                if draw_brim_color_swatch(
                                    ui,
                                    ("brim-sw-chg", row_id.as_str()),
                                    &mut pref.charge_color,
                                    BRIM_DEFAULT_CHARGE,
                                    "充电",
                                ) {
                                    dirty = true;
                                }
                            });

                            // 主题色
                            cell_center(ui, COL_SWATCH, 36.0, |ui| {
                                if draw_brim_color_swatch(
                                    ui,
                                    ("brim-sw-theme", row_id.as_str()),
                                    &mut pref.theme_color,
                                    BRIM_DEFAULT_THEME,
                                    "主题",
                                ) {
                                    dirty = true;
                                }
                            });

                            // 离线设备提供「忘记」按钮
                            if !online {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(crate::locale::tx("忘记")).size(11.5).color(text_secondary))
                                            .frame(false),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    forget_idx = Some(idx);
                                }
                            }
                        });
                    });
                }
            }
        });

        ui.data_mut(|d| {
            if let Some(id) = renaming_id {
                d.insert_temp(edit_id_key, id);
            } else {
                d.remove::<String>(edit_id_key);
            }
        });

        if let Some((a, b)) = swap_move {
            self.settings.device_prefs.swap(a, b);
            dirty = true;
        }
        if let Some(idx) = forget_idx {
            let removed = self.settings.device_prefs.remove(idx);
            self.settings.bluetooth_pinned.retain(|id| id != &removed.id);
            dirty = true;
        }

        if dirty {
            // 将「收起时」开关同步到 bluetooth_pinned，保证与旧逻辑完全兼容
            let collapsed_ids: Vec<String> = self
                .settings
                .device_prefs
                .iter()
                .filter(|p| p.collapsed)
                .map(|p| p.id.clone())
                .collect();
            self.settings.bluetooth_pinned = collapsed_ids.clone();
            self.settings.bluetooth_resident_custom = !collapsed_ids.is_empty();
            self.settings.save();
        }
    }
}
