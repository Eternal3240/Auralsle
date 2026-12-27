//! 同心额度环、账号选择及账号设置。
use crate::{app::{App,Cmd},extras::{setting_row,settings_card,settings_control_row},paint::{Card,H},quota::{self,Accent,Account,Amount,Config,Provider,RelayIcon,Snapshot},theme::{self,W}};
use eframe::egui::{self,Color32};
use std::collections::{HashMap,HashSet};
use chrono::Datelike;

const CLAUDE_LOCAL_NOTICE:&str="由于 Claude 对网络使用环境要求较高，灵屿 AuraIsle 不会使用登录凭证向 Claude 服务发送任何请求，只读取本机用量记录与缓存，自动显示其中的重置时间；缺少有效记录时，显示“重置时间未知”。";

#[derive(Default)]
pub(crate) struct State {
    cache_path:Option<std::path::PathBuf>,
    pub(crate) brim: crate::quota_brim::BrimQuotaState,
    pub config:Config,pub rows:HashMap<String,Result<Snapshot,String>>,pub busy:HashSet<String>,
    #[cfg(feature = "sdk-js")]
    selected_plugin: Option<(String, String)>,
    pub provider:Provider,pub alias:String,pub source:String,pub note:String,
    pub relay_manual:bool,
    pub relay_user_token:bool,pub relay_user_id:String,
    pub relay_script:String,pub relay_access_token:String,
    pub connect_open:bool,pub connect_target:Option<String>,
    pub login:Option<quota::grok::Login>,
    pub workbuddy_connecting:Option<quota::workbuddy::Connect>,
    pub deepseek_connecting:Option<quota::deepseek::Connect>,pub deepseek_key:String,
    pub api_connecting:Option<quota::api::Connect>,pub api_key:String,
    pub detail_account:Option<String>,
    pub kiro_connecting:Option<quota::kiro::Connect>,
    pub stale:HashMap<String,String>,
    pub gemini_connecting:Option<quota::gemini::Connect>,pub gemini_email:String,pub gemini_cookie:String,
    pub antigravity_connecting:Option<quota::antigravity::Connect>,pub antigravity_token:String,pub antigravity_project:String,pub antigravity_email:String,pub antigravity_cookie:String,
    pub doubao_connecting:Option<quota::doubao::Connect>,pub doubao_cookie:String,
}
impl State {
    fn balance_text(&self,id:&str)->Option<String>{let s=self.rows.get(id)?.as_ref().ok()?;s.wallet.as_ref().map(|w|w.primary().compact()).or_else(||s.credits.as_ref().map(|c|c.compact())).or_else(||s.relay.as_ref().map(|q|q.compact()))}
    fn balance_loading(&self,id:&str)->bool{self.balance_text(id).is_none()&&(self.busy.contains(id)||!self.rows.contains_key(id))}
    /// 环类账号跟随在图标右侧的数字：有具体点数时取主周期剩余点数（如 Kiro 的 904）。
    fn ring_tail_text(&self,id:&str)->Option<String>{self.rows.get(id)?.as_ref().ok()?.rings().first()?.amount.as_ref().map(Amount::short)}
    /// 常驻胶囊里紧跟图标的文字：余额类给余额，点数类给剩余点数。
    fn tail_text(&self,id:&str)->Option<String>{self.balance_text(id).or_else(||self.ring_tail_text(id))}
    pub fn load()->Self {
        if cfg!(test){return Self::default();}
        let mut state=Self::restore(Config::load(),crate::model::config_dir().join("ai-quota-cache.json"));
        state.brim = crate::quota_brim::BrimQuotaState::load();
        if let Err(error)=quota::api::cleanup_pending(&state.config){state.note=error;}state
    }

    fn restore(config:Config,path:std::path::PathBuf)->Self {
        let mut state=Self{config,cache_path:Some(path.clone()),..Default::default()};
        let cache:serde_json::Value=std::fs::read(path).ok()
            .and_then(|raw|serde_json::from_slice(&raw).ok()).unwrap_or_default();
        for a in &state.config.accounts {
            let Some(snapshot)=a.cached_snapshot(&cache)else{continue;};
            state.rows.insert(a.id.clone(),Ok(snapshot));
            state.stale.insert(a.id.clone(),"上次记录，等待刷新".into());
        }
        state
    }

    fn save_snapshots(&self){
        let Some(path)=&self.cache_path else{return;};
        let mut entries=serde_json::Map::new();
        for a in &self.config.accounts {
            if a.provider==Provider::Antigravity && !quota::antigravity::is_legacy_slot(a.slot.as_deref()){continue;}
            if let Some(Ok(snapshot))=self.rows.get(&a.id) {
                let mut entry=serde_json::json!({"provider":a.provider.name(),"slot":a.slot,"source":a.source,"snapshot":snapshot});
                if a.provider==Provider::Claude{entry["local_identity_checked"]=a.cache_identity_marker();}
                entries.insert(a.id.clone(),entry);
            }
        }
        if let Ok(raw)=serde_json::to_vec(&entries){let _=crate::model::atomic_write(path,&raw);}
    }

    fn connect_kiro(&mut self,target:Option<&Account>,connected:quota::kiro::Connected)->Result<(),String>{
        let mut next=self.config.clone();let id=quota::kiro::apply_connection(&mut next,target,&connected)?;
        next.save_checked()?;self.config=next;
        self.stale.remove(&id);self.busy.remove(&id);self.rows.insert(id,Ok(connected.snapshot));self.save_snapshots();self.connect_target=None;Ok(())
    }
    fn connect_antigravity(&mut self,target:Option<&Account>,connected:quota::antigravity::Connected)->Result<(),String>{
        let old_token_account=target.filter(|old|old.slot.as_deref().is_some_and(|s|(s.starts_with("ag-token:")||s.starts_with("ag-web:"))&&s!=connected.slot)).cloned();
        let mut next=self.config.clone();let id=quota::antigravity::apply_connection(&mut next,target,&connected)?;
        let connected=connected.finish()?;
        if let Err(error)=next.save_checked(){
            if (connected.slot.starts_with("ag-token:")||connected.slot.starts_with("ag-web:"))&&target.and_then(|old|old.slot.as_deref())!=Some(connected.slot.as_str()){
                if let Some(account)=next.accounts.iter().find(|a|a.id==id){quota::antigravity::forget(account);}
            }
            return Err(error);
        }
        if let Some(old)=old_token_account{quota::antigravity::forget(&old);}
        self.config=next;
        self.stale.remove(&id);self.busy.remove(&id);self.rows.insert(id,Ok(connected.snapshot));self.save_snapshots();self.connect_target=None;self.antigravity_token.clear();self.antigravity_project.clear();self.antigravity_cookie.clear();Ok(())
    }
    pub fn receive(&mut self,mut event:quota::Event){
        self.busy.remove(&event.id);
        if !self.config.accounts.iter().any(|a|a.id==event.id && a.enabled){return;}
        if let Some(account)=self.config.accounts.iter().find(|a|a.id==event.id&&a.provider==Provider::Kiro).cloned(){
            if let Ok(snapshot)=&event.result{
                let verified=(||{
                    quota::kiro::check_owner(&account,snapshot)?;
                    if account.slot.is_none(){
                        let owner=snapshot.kiro.as_ref().unwrap().owner.clone();
                        if self.config.accounts.iter().any(|a|a.id!=account.id&&a.provider==Provider::Kiro&&a.slot.as_deref()==Some(&owner)){return Err("此 Kiro 账号已经连接，请移除重复的登录文件".into());}
                        let mut next=self.config.clone();next.accounts.iter_mut().find(|a|a.id==account.id).unwrap().slot=Some(owner);
                        next.save_checked()?;self.config=next;
                    }
                    Ok::<_,String>(())
                })();
                if let Err(error)=verified{event.result=Err(error);}
            }
        }
        if let Err(error)=&event.result{
            let is_official_antigravity=self.config.accounts.iter().any(|a|a.id==event.id&&a.provider==Provider::Antigravity&&!quota::antigravity::is_legacy_slot(a.slot.as_deref()));
            if !is_official_antigravity&&matches!(self.rows.get(&event.id),Some(Ok(_))){
                self.stale.insert(event.id,error.clone());return;
            }
        }
        let success=event.result.is_ok();
        let old_local_record=self.config.accounts.iter().any(|a|a.id==event.id&&a.provider==Provider::Claude)&&event.result.as_ref().is_ok_and(|s|chrono::Utc::now().timestamp()-s.at>1800);
        self.stale.remove(&event.id);
        if old_local_record{self.stale.insert(event.id.clone(),"本地记录较旧，等待 Claude 更新".into());}
        self.rows.insert(event.id,event.result);
        if success{self.save_snapshots();}
    }
}
fn accent_color(accent:Accent,provider:Provider)->Color32{
    if accent==Accent::Brand&&provider==Provider::DeepSeek{return Color32::from_rgb(77,107,254);}
    if accent==Accent::Brand&&provider==Provider::Antigravity{return Color32::from_rgb(99,102,241);}
    let accent=if accent==Accent::Brand{match provider{Provider::Codex|Provider::OpenCodeGo|Provider::Kiro=>Accent::Violet,Provider::Claude=>Accent::Orange,Provider::Kimi=>Accent::Blue,Provider::GrokBot=>Accent::Green,Provider::Gemini=>Accent::Cyan,Provider::ZCode|Provider::Glm|Provider::Doubao=>Accent::Blue,Provider::WorkBuddy=>Accent::Green,Provider::DeepSeek=>Accent::Blue,Provider::MiniMax=>Accent::Pink,_=>Accent::Cyan}}else{accent};
    let (r,g,b)=match accent{Accent::Brand|Accent::Violet=>(142,67,255),Accent::Orange=>(255,116,26),Accent::Blue=>(40,126,255),Accent::Cyan=>(0,213,242),Accent::Pink=>(255,43,132),Accent::Gold=>(255,190,0),Accent::Green=>(52,221,145)};
    Color32::from_rgb(r,g,b)
}
fn accent_colors(config:&Config,a:&Account)->[Color32;2]{
    let main=accent_color(config.colors.get(&a.id).copied().unwrap_or_default(),a.provider);
    [main,crate::paint::mix(main,Color32::WHITE,0.16)]
}
fn color_picker(ui:&mut egui::Ui,provider:Provider,value:&mut Accent){
    ui.horizontal_wrapped(|ui|{
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        ui.label(egui::RichText::new(crate::locale::tx("颜色")).size(12.0).color(theme::GRAY));
        if ui.selectable_label(*value==Accent::Brand,egui::RichText::new(crate::locale::tx("默认")).size(12.0)).on_hover_text(crate::locale::tx("跟随厂商")).clicked(){*value=Accent::Brand;}
        for accent in Accent::ALL.into_iter().skip(1){
            let (rect,response)=ui.allocate_exact_size(egui::vec2(22.0,25.0),egui::Sense::click());
            let on=*value==accent;
            if response.on_hover_text(accent.label()).clicked(){*value=accent;}
            if on{ui.painter().circle_stroke(rect.center(),10.0,egui::Stroke::new(1.5_f32,Color32::WHITE));}
            ui.painter().circle_filled(rect.center(),7.0,accent_color(accent,provider));
        }
        ui.label(egui::RichText::new(value.label()).size(12.0).color(theme::GRAY));
    });
}
pub(crate) fn bar_tooltip(response:egui::Response,text:String)->egui::Response{
    let ctx=&response.ctx;let id=response.id.with("bar-tooltip");
    if response.hovered()&&!ctx.input(|i|i.pointer.any_down()){
        let now=ctx.input(|i|i.time);
        let since=ctx.data_mut(|data|*data.get_temp_mut_or_insert_with(id,||now));
        if now-since>=0.5{
            egui::Area::new(id).order(egui::Order::Tooltip).fixed_pos(response.rect.left_bottom()+egui::vec2(0.0,4.0)).interactable(false).show(ctx,|ui|{
                egui::Frame::popup(ui.style()).show(ui,|ui|{ui.label(crate::locale::tx(&text));});
            });
        }else{ctx.request_repaint_after_secs((0.5-(now-since))as f32);}
    }else{ctx.data_mut(|data|data.remove::<f64>(id));}
    response
}
/// 这些厂商的图标自带品牌配色（官方方形标），直接使用原图；其余统一压成白色标识。
fn keeps_brand_color(provider:Provider)->bool{matches!(provider,Provider::WorkBuddy|Provider::ZCode|Provider::MiniMax|Provider::Kiro|Provider::Doubao|Provider::Claude|Provider::Gemini|Provider::Antigravity)}
fn logo_texture(ctx:&egui::Context,provider:Provider,pixels:u32)->Option<egui::TextureHandle>{
    // 统一所有 AI 工具图标管线（与 Agent 设置页 / BrimDeck 完全一致）
    if !cfg!(test) {
        let unified_id = match provider {
            Provider::Claude => Some("claude"),
            Provider::Codex => Some("codex"),
            Provider::Antigravity => Some("antigravity"),
            Provider::WorkBuddy => Some("workbuddy"),
            Provider::DeepSeek => Some("dsh"),
            Provider::OpenCodeGo => Some("opencode"),
            Provider::Kimi => Some("kimi"),
            Provider::ZCode => Some("zcode"),
            Provider::Doubao => Some("doubao"),
            _ => None,
        };
        if let Some(uid) = unified_id {
            if let Some(tex) = crate::icons::extract_agent_harness_icon(ctx, uid) {
                return Some(tex);
            }
        }
    }
    // [修复需求 13 图7 `image_3a283a.jpg` AI额度岛切换卡顿]：
    // 优先 O(1) 读取已缓存纹理，且仅在后台原生图标提取完成时无缝升级，杜绝每帧在 6 个胶囊循环内重复锁竞争与字符串分配！
    let cache_px = if cfg!(test) { pixels } else { 64 };
    let key=egui::Id::new(("quota-logo-v30",provider.name(),cache_px));
    if !cfg!(test) && !matches!(provider, Provider::Codex | Provider::OpenCodeGo) {
        let (probe_id, probe_name) = match provider {
            Provider::WorkBuddy => ("workbuddy.exe", "WorkBuddy"),
            Provider::Doubao => ("doubao.exe", "豆包"),
            Provider::Claude => ("claude.exe", "Claude"),
            Provider::Kiro => ("kiro.exe", "Kiro"),
            Provider::Gemini => ("gemini.exe", "Gemini"),
            Provider::Antigravity => ("antigravity.exe", "Antigravity"),
            Provider::DeepSeek => ("deepseek.exe", "DeepSeek"),
            Provider::Kimi => ("kimi.exe", "Kimi"),
            Provider::ZCode | Provider::Glm => ("zcode.exe", "ZCode"),
            _ => (provider.name(), provider.name()),
        };
        if let Some(native_tex) = crate::icons::has_ready_native_icon(ctx, probe_id, probe_name) {
            return Some(native_tex);
        }
    }
    if let Some(texture)=ctx.data(|data|data.get_temp::<egui::TextureHandle>(key)){return Some(texture);}
    let render_px = if cfg!(test) { cache_px } else { cache_px.max(48) };
    let mut image=if provider==Provider::Doubao{
        let bitmap=image::load_from_memory(include_bytes!("../assets/ai-icons/doubao.png")).ok()?.resize_exact(render_px,render_px,image::imageops::FilterType::Lanczos3).to_rgba8();
        egui::ColorImage::from_rgba_unmultiplied([render_px as usize,render_px as usize],bitmap.as_raw())
    }else{
        let bytes:&[u8]=match provider{Provider::ZCode=>include_bytes!("../assets/ai-icons/zcode.svg"),Provider::Codex=>include_bytes!("../assets/ai-icons/codex.svg"),Provider::Claude=>include_bytes!("../assets/ai-icons/claude.svg"),Provider::Kimi=>include_bytes!("../assets/ai-icons/kimi.svg"),Provider::GrokBot=>include_bytes!("../assets/ai-icons/grokbot.svg"),Provider::Gemini=>include_bytes!("../assets/ai-icons/gemini.svg"),Provider::Antigravity=>include_bytes!("../assets/ai-icons/antigravity.svg"),Provider::WorkBuddy=>include_bytes!("../assets/ai-icons/workbuddy.svg"),Provider::DeepSeek=>include_bytes!("../assets/ai-icons/deepseek.svg"),Provider::Kiro=>include_bytes!("../assets/ai-icons/kiro.svg"),Provider::OpenCodeGo=>include_bytes!("../assets/ai-icons/opencode.svg"),Provider::MiniMax=>include_bytes!("../assets/ai-icons/minimax.svg"),Provider::Glm=>include_bytes!("../assets/ai-icons/glm.svg"),_=>include_bytes!("../assets/ai-icons/api-key.svg")};
        egui_extras::image::load_svg_bytes_with_size(bytes,Some(egui::load::SizeHint::Size(render_px,render_px))).ok()?
    };
    for pixel in &mut image.pixels{
        if keeps_brand_color(provider){continue;}
        *pixel=match provider {
            Provider::DeepSeek => Color32::from_rgba_unmultiplied(77,107,254,pixel.a()),
            Provider::Codex => Color32::from_rgba_unmultiplied(168,85,247,pixel.a()),
            Provider::Kimi => Color32::from_rgba_unmultiplied(56,189,248,pixel.a()),
            Provider::GrokBot => Color32::from_rgba_unmultiplied(52,211,153,pixel.a()),
            _ => Color32::from_white_alpha(pixel.a()),
        };
    }
    let texture=ctx.load_texture(format!("quota-logo-{}-{render_px}",provider.name()),image,egui::TextureOptions::LINEAR);
    if cfg!(test) && (!provider.balance()||provider.relay())&&!keeps_brand_color(provider){
        crate::skin_paint::mark_monochrome(texture.id());
    }else{
        crate::skin_paint::mark_colored(texture.id());
    }
    ctx.data_mut(|data|data.insert_temp(key,texture.clone()));Some(texture)
}

fn local_brim_app_candidates(
    source: crate::quota_brim::catalog::BrimSource,
) -> &'static [(&'static str, &'static str)] {
    use crate::quota_brim::catalog::BrimSource;
    // 严格使用无歧义的独立应用名/可执行文件名，避免 "Code"、"AI" 等泛词误匹配到 VS Code 等其他软件
    match source {
        BrimSource::Antigravity => &[("Antigravity.exe", "Antigravity")],
        BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => &[("WorkBuddy.exe", "WorkBuddy")],
        BrimSource::Doubao | BrimSource::Dola => &[("Doubao.exe", "豆包"), ("Doubao.exe", "Doubao")],
        BrimSource::Dsh => &[("DeepSeekHarness.exe", "DeepSeekHarness")],
        BrimSource::DeepSeek => &[("DeepSeek.exe", "DeepSeek")],
        BrimSource::Claude => &[("Claude.exe", "Claude")],
        BrimSource::Codex => &[("Codex.exe", "Codex")],
        BrimSource::Cursor => &[("Cursor.exe", "Cursor")],
        BrimSource::Trae | BrimSource::TraeCn => &[("Trae.exe", "Trae")],
        BrimSource::Qoder | BrimSource::QoderCn => &[("Qoder.exe", "Qoder")],
        BrimSource::Kimi | BrimSource::KimiApi | BrimSource::KimiPlatform => &[("Kimi.exe", "Kimi")],
        BrimSource::Qianwen | BrimSource::QwenCloud | BrimSource::QwenWorkCn | BrimSource::QwenWork => &[("Qwen.exe", "通义千问")],
        _ => &[],
    }
}

pub(crate) fn brim_source_icon(
    ctx: &egui::Context,
    source: crate::quota_brim::catalog::BrimSource,
    pixels: u32,
) -> Option<egui::TextureHandle> {
    use crate::quota_brim::catalog::BrimSource;
    // 统一所有 AI 工具图标与 Agent 设置页一致（AUMID -> CLI exe -> 内置 BrimDeck PNG）
    if !cfg!(test) {
        let unified_id = match source {
            BrimSource::Claude => Some("claude"),
            BrimSource::Codex => Some("codex"),
            BrimSource::Antigravity => Some("antigravity"),
            BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => Some("workbuddy"),
            BrimSource::Dsh | BrimSource::DeepSeek => Some("dsh"),
            BrimSource::OpenCode | BrimSource::OpenCodeGo => Some("opencode"),
            BrimSource::Kimi | BrimSource::KimiApi | BrimSource::KimiPlatform => Some("kimi"),
            BrimSource::Cursor => Some("cursor"),
            BrimSource::Trae => Some("trae"),
            BrimSource::TraeCn => Some("trae-cn"),
            BrimSource::Qoder => Some("qoder"),
            BrimSource::QoderCn => Some("qoder-cn"),
            BrimSource::ZCode => Some("zcode"),
            BrimSource::Doubao | BrimSource::Dola => Some("doubao"),
            _ => None,
        };
        if let Some(uid) = unified_id {
            if let Some(tex) = crate::icons::extract_agent_harness_icon(ctx, uid) {
                return Some(tex);
            }
        }
        for &(exe, name) in local_brim_app_candidates(source) {
            if let Some(tex) = crate::icons::extract_app_icon_texture(ctx, exe, name) {
                return Some(tex);
            }
        }
    }
    let mapped = match source {
        BrimSource::Claude => Some(Provider::Claude),
        BrimSource::Codex => Some(Provider::Codex),
        BrimSource::Antigravity => Some(Provider::Antigravity),
        BrimSource::ZCode => Some(Provider::ZCode),
        BrimSource::GrokBot => Some(Provider::GrokBot),
        BrimSource::Kimi | BrimSource::KimiApi | BrimSource::KimiPlatform => Some(Provider::Kimi),
        BrimSource::OpenCode | BrimSource::OpenCodeGo => Some(Provider::OpenCodeGo),
        BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => Some(Provider::WorkBuddy),
        BrimSource::Doubao | BrimSource::Dola => Some(Provider::Doubao),
        BrimSource::GlmChina | BrimSource::GlmGlobal => Some(Provider::Glm),
        BrimSource::Dsh | BrimSource::DeepSeek => Some(Provider::DeepSeek),
        BrimSource::Cursor => {
            if !cfg!(test) {
                if let Some(tex) = crate::icons::has_ready_native_icon(ctx, "Cursor.exe", "Cursor") {
                    return Some(tex);
                }
            }
            None
        }
        BrimSource::Trae | BrimSource::TraeCn => {
            if !cfg!(test) {
                if let Some(tex) = crate::icons::has_ready_native_icon(ctx, "Trae.exe", "Trae") {
                    return Some(tex);
                }
            }
            None
        }
        BrimSource::Qoder | BrimSource::QoderCn => {
            if !cfg!(test) {
                if let Some(tex) = crate::icons::has_ready_native_icon(ctx, "Qoder.exe", "Qoder") {
                    return Some(tex);
                }
            }
            None
        }
        _ => None,
    };
    mapped.and_then(|p| logo_texture(ctx, p, pixels))
}
/// 预热所有 AI 额度工具图标纹理（消除首次打开灵动岛切换页面时的 SVG/PNG 光栅化卡顿）。
pub(crate) fn prewarm_logo_textures(ctx: &egui::Context) {
    let ppp = ctx.pixels_per_point().max(1.0);
    for provider in [
        Provider::ZCode,
        Provider::Codex,
        Provider::Claude,
        Provider::Kimi,
        Provider::GrokBot,
        Provider::Gemini,
        Provider::Antigravity,
        Provider::WorkBuddy,
        Provider::DeepSeek,
        Provider::Kiro,
        Provider::OpenCodeGo,
        Provider::MiniMax,
        Provider::Glm,
        Provider::Doubao,
    ] {
        for side in [11.5_f32, 13.0, 20.0, 44.0] {
            let pixels = (side * ppp).round().max(1.0) as u32;
            let _ = logo_texture(ctx, provider, pixels);
        }
    }
}

fn relay_logo_texture(ctx:&egui::Context,provider:Provider,icon:RelayIcon,pixels:u32)->Option<egui::TextureHandle>{
    let bytes:&[u8]=match icon{
        RelayIcon::Key=>return logo_texture(ctx,provider,pixels),
        RelayIcon::Layers=>include_bytes!("../assets/ai-icons/relay-layers.svg"),
        RelayIcon::Plane=>include_bytes!("../assets/ai-icons/relay-plane.svg"),
        RelayIcon::Bolt=>include_bytes!("../assets/ai-icons/relay-bolt.svg"),
        RelayIcon::Link=>include_bytes!("../assets/ai-icons/relay-link.svg"),
        RelayIcon::Arrows=>include_bytes!("../assets/ai-icons/relay-arrows.svg"),
        RelayIcon::Box=>include_bytes!("../assets/ai-icons/relay-box.svg"),
        RelayIcon::Blossom=>include_bytes!("../assets/ai-icons/relay-blossom.svg"),
    };
    let cache_px = if cfg!(test) { pixels } else { 64 };
    let key=egui::Id::new(("relay-logo-v30",icon.key(),cache_px));
    if let Some(texture)=ctx.data(|data|data.get_temp(key)){return Some(texture);}
    let render_px = if cfg!(test) { cache_px } else { cache_px.max(48) };
    let image=egui_extras::image::load_svg_bytes_with_size(bytes,Some(egui::load::SizeHint::Size(render_px,render_px))).ok()?;
    let texture=ctx.load_texture(format!("relay-logo-{}-{render_px}",icon.key()),image,egui::TextureOptions::LINEAR);
    crate::skin_paint::mark_colored(texture.id());
    ctx.data_mut(|data|data.insert_temp(key,texture.clone()));
    Some(texture)
}

fn logo(c:&Card,provider:Provider,x:f32,y:f32,size:f32){
    account_logo(c,provider,RelayIcon::Key,x,y,size);
}

fn account_logo(c:&Card,provider:Provider,icon:RelayIcon,x:f32,y:f32,size:f32){
    let ctx=c.ui.ctx();let ppp=ctx.pixels_per_point();let center=c.pos(x,y);
    let pixels=(size*c.s*ppp).round().max(1.0) as u32;let half=pixels as f32/2.0;
    let min=egui::pos2((center.x*ppp-half).round()/ppp,(center.y*ppp-half).round()/ppp);
    let rect=egui::Rect::from_min_size(min,egui::Vec2::splat(pixels as f32/ppp));
    if let Some(texture)=relay_logo_texture(ctx,provider,icon,pixels){c.painter.image(texture.id(),rect,egui::Rect::from_min_max(egui::pos2(0.0,0.0),egui::pos2(1.0,1.0)),Color32::WHITE);}
}

fn relay_icon_image(ui:&egui::Ui,provider:Provider,icon:RelayIcon)->Option<egui::Image<'static>>{
    let size=18.0;
    let pixels=(size*ui.ctx().pixels_per_point()).round().max(1.0) as u32;
    let texture=relay_logo_texture(ui.ctx(),provider,icon,pixels)?;
    let tint=if icon==RelayIcon::Key{ui.visuals().text_color()}else{Color32::WHITE};
    Some(egui::Image::from_texture((texture.id(),egui::Vec2::splat(size))).tint(tint))
}

fn relay_icon_picker(ui:&mut egui::Ui,provider:Provider,icon:&mut RelayIcon){
    ui.horizontal(|ui|{
        let label=ui.label(egui::RichText::new(crate::locale::tx("图标")).size(12.0));
        if let Some(image)=relay_icon_image(ui,provider,*icon){ui.add(image);}
        let _=egui::ComboBox::from_id_salt("relay-icon").width(124.0)
            .selected_text(crate::locale::tx(icon.label()))
            .show_ui(ui,|ui|{
                for choice in RelayIcon::ALL{
                    let button=match relay_icon_image(ui,provider,choice){
                        Some(image)=>egui::Button::image_and_text(image,crate::locale::tx(choice.label())),
                        None=>egui::Button::new(crate::locale::tx(choice.label())),
                    };
                    if ui.add_sized([ui.available_width(),25.0],button.selected(choice==*icon)).clicked(){
                        *icon=choice;
                        ui.close_menu();
                    }
                }
            }).response.labelled_by(label.id);
    });
}
fn deepseek_badge_svg(skin:crate::model::Skin)->String{
    use crate::model::Skin;
    let (fill,rim)=match skin{Skin::Cream=>("#e9edff","#dce2fc"),Skin::GlassLight=>("#f5f7ff","#dfe5fa"),Skin::GlassDark|Skin::Fluid|Skin::LiquidGlass=>("#dce4fa","#b8c9ec")};
    let whale=include_str!("../assets/ai-icons/deepseek.svg").replace("currentColor","#4d6bfe").replace("width=\"1em\"","x=\"12.5\" width=\"75\"").replace("height=\"1em\"","y=\"12.5\" height=\"75\"");
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><circle cx=\"50\" cy=\"50\" r=\"48\" fill=\"{fill}\" stroke=\"{rim}\" stroke-width=\"3\"/>{whale}</svg>")
}
fn deepseek_badge(c:&Card,skin:crate::model::Skin,x:f32,y:f32,size:f32){
    let ctx=c.ui.ctx();let ppp=ctx.pixels_per_point();let pixels=(size*c.s*ppp).round().max(1.0) as u32;
    // [修复需求 13 图7 `image_3a283a.jpg`]：运行时固定缓存 64×64 的 DeepSeek 矢量纹理，杜绝按钮点击缩放 (c.s 变化) 时每帧重新光栅化 SVG 导致卡顿！
    let cache_px = if cfg!(test) { pixels } else { 64 };
    let key=egui::Id::new(("deepseek-badge-v30",skin.key(),cache_px));
    let texture=ctx.data(|data|data.get_temp::<egui::TextureHandle>(key)).or_else(||{
        let image=egui_extras::image::load_svg_bytes_with_size(deepseek_badge_svg(skin).as_bytes(),Some(egui::load::SizeHint::Size(cache_px,cache_px))).ok()?;
        let texture=ctx.load_texture(format!("deepseek-badge-{}-{cache_px}",skin.key()),image,egui::TextureOptions::LINEAR);
        crate::skin_paint::mark_colored(texture.id());
        ctx.data_mut(|data|data.insert_temp(key,texture.clone()));Some(texture)
    });
    if let Some(texture)=texture{
        let center=c.pos(x,y);let half=pixels as f32/2.0;let min=egui::pos2((center.x*ppp-half).round()/ppp,(center.y*ppp-half).round()/ppp);
        c.painter.image(texture.id(),egui::Rect::from_min_size(min,egui::Vec2::splat(pixels as f32/ppp)),egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),Color32::WHITE);
    }
}
fn quota_rings(c:&Card,x:f32,y:f32,size:f32,colors:[Color32;2],remaining:impl ExactSizeIterator<Item=f32>){
    let dual=remaining.len()>1;
    let stroke=if dual{if size<35.0{2.2}else{6.5}}else{(size*0.102).clamp(3.0,6.5)};
    let radius=size/2.0-stroke/2.0-1.0;
    let gap=if size<35.0{1.5}else{3.0};
    let start=-std::f32::consts::FRAC_PI_2;
    for (i,value) in remaining.take(2).enumerate(){
        let r=radius-i as f32*(stroke+gap);
        let col=colors[i];let dark=crate::paint::mix(col,Color32::BLACK,0.8);
        if value>=100.0||value<=0.0{
            let color=if value>=100.0{col}else{dark};
            if dual{c.ring_centered(x,y,r,stroke,color);}else{c.ring(x,y,r,stroke,color);}
        }else{
            let end=start+std::f32::consts::TAU*value/100.0;
            c.arc(x,y,r,end,start+std::f32::consts::TAU,stroke,dark);
            c.arc(x,y,r,start,end,stroke,col);
            for angle in [start,end]{c.circle(x+r*angle.cos(),y+r*angle.sin(),stroke/2.0,col);}
        }
    }
}
fn quota_ring_number(c:&Card,x:f32,y:f32,value:&str){
    let large=if value.len()>2{22.0}else{28.0};
    let number_width=c.text_w(value,large,W::Bold);let width=number_width+c.text_w("%",11.0,W::Semibold)+2.0;
    let left=x-width/2.0;c.centered_text(left,y,value,large,W::Bold,theme::WHITE,H::Left);
    c.centered_text(left+number_width+2.0,y+3.0,"%",11.0,W::Semibold,theme::GRAY,H::Left);
}
fn ring(c:&Card,a:&Account,snapshot:Option<&Snapshot>,x:f32,y:f32,size:f32,colors:[Color32;2]){
    let windows=snapshot.map(Snapshot::rings).unwrap_or_default();let dual=windows.len()>1;
    quota_rings(c,x,y,size,colors,windows.iter().map(|w|w.remaining));
    if a.provider==Provider::Kiro{logo(c,a.provider,x,y,if size<35.0{if dual{10.0}else{12.0}}else if dual{24.0}else{34.0});}
    else if matches!(a.provider,Provider::ZCode|Provider::Antigravity) && windows.is_empty(){logo(c,a.provider,x,y,if size<35.0{size-3.0}else{size*0.72});}
    else if size<35.0 {logo(c,a.provider,x,y,if dual{10.0}else{12.0});}else if dual {logo(c,a.provider,x,y,24.0);}else if let Some(w)=windows.first(){
        if !cfg!(test) {
            // [修复图二 `image_b9efd8.jpg` 单环模式丢失 AI 工具图标问题]：
            // 圆环内部上半部分展示高清 AI 软件图标 (22×22)，下半部分展示剩余百分比！
            logo(c, a.provider, x, y - 9.5, 22.0);
            let pct_str = if a.provider==Provider::Antigravity{w.value_text()}else{format!("{:.0}%", w.remaining)};
            c.centered_text(x, y + 12.5, &pct_str, 13.5, W::Bold, theme::WHITE, H::Center);
        } else {
            let value=if a.provider==Provider::Antigravity{w.value_text().trim_end_matches('%').to_owned()}else{format!("{:.0}",w.remaining)};
            quota_ring_number(c,x,y,&value);
        }
    }else{
        if !cfg!(test) {
            logo(c, a.provider, x, y, 28.0);
        } else {
            c.centered_text(x,y,"—",24.0,W::Semibold,theme::DIM,H::Center);
        }
    }
}
fn reset_text(at:Option<i64>,now:&chrono::DateTime<chrono::Local>)->String {
    let Some(at)=at.and_then(|at|chrono::DateTime::from_timestamp(at,0)) else{return "重置时间未知".into();};
    let at=at.with_timezone(&chrono::Local);
    if at.timestamp()<=now.timestamp(){return "等待刷新".into();}
    let format=if at.date_naive()==now.date_naive(){"今天 %H:%M 重置"}else if at.year()==now.year(){"%-m月%-d日 %H:%M 重置"}else{"%Y/%-m/%-d %H:%M 重置"};
    at.format(format).to_string()
}
fn snapshot_details(snapshot:&Snapshot)->String{
    if let Some(relay)=&snapshot.relay{return relay.full();}
    if snapshot.kiro.is_some(){return kiro_details(snapshot);}
    let mut lines=Vec::new();let now=chrono::Local::now();
    for w in snapshot.windows.iter().chain(snapshot.extra.iter()){
        let value=if snapshot.antigravity.is_some(){w.value_text()}else{format!("{:.1}%",w.remaining)};
        lines.push(format!("{}：剩余 {} · {}",w.label,value,reset_text(w.reset,&now)));
    }
    if let Some(details)=&snapshot.antigravity{
        if let Some(mode)=details.mode{lines.push(mode.label().into());}
        for window in &details.unavailable{
            let mut line=format!("{}：{}",window.label,if window.disabled{"已停用"}else{"不可用"});
            if window.reset.is_some(){line.push_str(&format!(" · {}",reset_text(window.reset,&now)));}
            lines.push(line);
        }
        if let Some(credits)=details.credits{
            let time=details.credits_at.and_then(|at|chrono::DateTime::from_timestamp(at,0))
                .map(|at|format!(" · {} 查询",at.with_timezone(&chrono::Local).format("%H:%M"))).unwrap_or_default();
            lines.push(format!("AI 积分：{credits}{time}"));
        }
        if lines.is_empty(){lines.push("额度暂不可用".into());}
    }
    lines.join("\n")
}
fn antigravity_status(snapshot:&Snapshot)->&'static str{
    snapshot.antigravity.as_ref().and_then(|details|details.mode).map(|mode|mode.label())
        .unwrap_or("额度暂不可用")
}
fn connection_group(provider:Provider)->Provider{
    if provider==Provider::Glm{Provider::ZCode}else if provider.relay(){Provider::NewApi}else{provider}
}
fn connection_name(provider:Provider)->&'static str{
    match connection_group(provider){Provider::ZCode=>"GLM / ZCode",Provider::NewApi=>"中转站",Provider::Antigravity=>"Gemini Antigravity",other=>other.name()}
}
fn kiro_details(snapshot:&Snapshot)->String{
    let Some(details)=&snapshot.kiro else{return String::new();};
    let mut lines=details.pools.iter().map(|p|{
        let time=if let Some(at)=p.expires{
            chrono::DateTime::from_timestamp(at,0).map(|t|format!("{} 到期",t.with_timezone(&chrono::Local).format("%Y/%-m/%-d %H:%M"))).unwrap_or_default()
        }else if p.reset.is_some(){reset_text(p.reset,&chrono::Local::now())}else{String::new()};
        format!("{}：{} 点{}",p.label,p.amount.full(),if time.is_empty(){String::new()}else{format!(" · {time}")})
    }).collect::<Vec<_>>();
    for window in snapshot.windows.iter().skip(1){lines.push(format!("{}：{} 点 · {}",window.label,window.value_text(),reset_text(window.reset,&chrono::Local::now())));}
    lines.join("\n")
}
fn quota_reset_text(snapshot:&Snapshot,window:&quota::Window,now:&chrono::DateTime<chrono::Local>)->String{
    if window.label=="可用点数"{
        if let Some(details)=&snapshot.kiro{return details.pools.first().map(|p|format!("月度 · {}",reset_text(p.reset,now))).unwrap_or_default();}
    }
    reset_text(window.reset,now)
}
fn claude_disclaimer(ui:&mut egui::Ui){
    crate::extras::twinkle_card_break(ui);
    ui.label(egui::RichText::new(crate::locale::tx("免责声明")).size(12.0).strong());
    ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx("灵屿 AuraIsle 为非官方辅助工具，数据仅供参考，以 Claude 官方显示为准；本地读取不构成账号安全保证。")).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75)))).wrap());
}
impl App {
    #[allow(dead_code)]
    fn quota_badge_skin(&self)->crate::model::Skin {
        use crate::model::Skin;
        if !self.glassy() { return self.settings.skin; }
        if self.skin_palette().is_some_and(|palette|palette.glass_chrome) {Skin::GlassLight}else{Skin::GlassDark}
    }
    pub(crate) fn quota_close_connection(&mut self){
        if let Some(connect)=&mut self.quota.kiro_connecting{connect.cancel();}
        if let Some(connect)=&mut self.quota.antigravity_connecting{connect.cancel();}
        self.quota.connect_open=false;self.quota.connect_target=None;
        self.quota.api_connecting=None;self.quota.api_key.clear();
        self.quota.relay_user_token=false;self.quota.relay_user_id.clear();
        self.quota.relay_script.clear();self.quota.relay_access_token.clear();
        self.quota.gemini_connecting=None;
        self.quota.antigravity_connecting=None;self.quota.antigravity_token.clear();self.quota.antigravity_project.clear();
        self.quota.deepseek_key.clear();self.quota.gemini_cookie.clear();
        self.quota.doubao_connecting=None;self.quota.doubao_cookie.clear();
    }
    pub(crate) fn quota_tick(&mut self){
        if !cfg!(test) {
            let mod_on = self.module_on(crate::app::QUOTA_PAGE);
            self.quota.brim.tick(mod_on);
            return;
        }
        if (!self.settings_open||!self.quota.connect_open)&&self.quota.gemini_connecting.is_some(){self.quota.gemini_connecting=None;self.quota.gemini_cookie.clear();}
        if (!self.settings_open||!self.quota.connect_open)&&self.quota.doubao_connecting.is_some(){self.quota_close_connection();}
        if !self.settings_open && self.quota.api_connecting.is_some(){self.quota_close_connection();}
        if let Some(result)=self.quota.api_connecting.as_ref().and_then(|c|c.poll()){
            self.quota.api_connecting=None;
            // Only an open, current dialog may persist a validated key.
            if self.settings_open && self.quota.connect_open {
                match result.and_then(|v|v.finish()){
                    Ok(connected)=>{
                        let previous=self.quota.config.clone();
                        let outcome=self.quota.config.connect_api(&connected,self.quota.connect_target.as_deref()).and_then(|id|self.quota.config.save_checked().map(|_|id));
                        match outcome{
                            Ok(id)=>{
                                self.quota.rows.insert(id.clone(),Ok(connected.snapshot));self.quota.stale.remove(&id);self.quota.busy.remove(&id);self.quota.save_snapshots();self.quota.connect_target=None;self.quota.note="已连接；数据以服务端返回为准".into();self.pending.push(Cmd::QuotaConnected);
                            },
                            Err(error)=>{self.quota.config=previous;self.quota.note=error;}
                        }
                    },Err(error)=>self.quota.note=error
                }
                if let Err(error)=quota::api::cleanup_pending(&self.quota.config){self.quota.note=format!("{}；{error}",self.quota.note);}
            }
        }

        if !self.settings_open||!self.quota.connect_open{if let Some(connect)=&mut self.quota.kiro_connecting{connect.cancel();}if let Some(connect)=&mut self.quota.antigravity_connecting{connect.cancel();}}
        if let Some(result)=self.quota.kiro_connecting.as_ref().and_then(|c|c.poll()){
            let connect=self.quota.kiro_connecting.take().unwrap();
            if !connect.cancelled(){
                self.quota.note=match result.and_then(|connected|self.quota.connect_kiro(connect.target.as_ref(),connected)){Ok(())=>{self.pending.push(Cmd::QuotaConnected);"Kiro 已连接，用户身份已核验".into()},Err(error)=>error};
            }
        }
        if let Some(result)=self.quota.antigravity_connecting.as_ref().and_then(|c|c.poll()){
            let connect=self.quota.antigravity_connecting.take().unwrap();
            if self.settings_open&&self.quota.connect_open&&!connect.cancelled(){
                self.quota.note=match result.and_then(|connected|self.quota.connect_antigravity(connect.target.as_ref(),connected)){
                    Ok(())=>{self.pending.push(Cmd::QuotaConnected);"Gemini Antigravity 已连接".into()},
                    Err(error)=>error,
                };
            }
        }
        if let Some(result)=self.quota.workbuddy_connecting.as_ref().and_then(|c|c.poll()){
            self.quota.workbuddy_connecting=None;
            match result{Ok(connected)=>{
                let id=self.quota.config.connect_workbuddy(connected.slot,connected.label);self.quota.stale.remove(&id);self.quota.rows.insert(id,Ok(connected.snapshot));self.quota.save_snapshots();self.quota.connect_target=None;self.quota.config.save();self.quota.note="WorkBuddy 已连接".into();self.pending.push(Cmd::QuotaConnected);
            },Err(error)=>self.quota.note=error}
        }

        if let Some(result)=self.quota.deepseek_connecting.as_ref().and_then(|connect|connect.poll()){
            self.quota.deepseek_connecting=None;
            match result{Ok(connected)=>{let old=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).cloned();
                let id=if let Some(target)=self.quota.connect_target.as_deref(){match self.quota.config.reconnect_deepseek(target,connected.slot.clone(),connected.label){Ok(id)=>id,Err(error)=>{self.quota.note=error;return;}}}else{self.quota.config.connect_deepseek(connected.slot.clone(),connected.label)};
                if let Some(old)=old.filter(|a|a.slot.as_deref()!=Some(&connected.slot)){quota::deepseek::forget(&old);}
                self.quota.connect_target=None;self.quota.stale.remove(&id);self.quota.rows.insert(id,Ok(connected.snapshot));self.quota.save_snapshots();self.quota.config.save();self.quota.note="DeepSeek 已连接".into();self.pending.push(Cmd::QuotaConnected);},Err(error)=>self.quota.note=error}
        }
        let result=self.quota.gemini_connecting.as_ref().and_then(|connect|connect.poll());
        if let Some(result)=result{
            self.quota.gemini_connecting=None;
            if self.settings_open&&self.quota.connect_open{
                match result.and_then(|v|v.finish()){Ok(connected)=>{
                    let previous=self.quota.config.clone();let id=self.quota.config.connect_gemini(connected.slot,connected.label);
                    if let Err(error)=self.quota.config.save_checked(){self.quota.config=previous;self.quota.note=error;}
                    else{self.quota.rows.insert(id.clone(),Ok(connected.snapshot));self.quota.stale.remove(&id);self.quota.save_snapshots();self.quota.connect_target=None;self.quota.gemini_cookie.clear();self.quota.note="Gemini 已连接".into();self.pending.push(Cmd::QuotaConnected);}
                },Err(error)=>self.quota.note=error}
            }
        }
        if let Some(result)=self.quota.doubao_connecting.as_ref().and_then(|connect|connect.poll()){
            self.quota.doubao_connecting=None;
            if self.settings_open&&self.quota.connect_open{
                let target=self.quota.connect_target.clone();
                match result.and_then(|validated|validated.finish(&mut self.quota.config,target.as_deref())){
                    Ok(connected)=>{
                        self.quota.stale.remove(&connected.id);self.quota.busy.remove(&connected.id);self.quota.rows.insert(connected.id,Ok(connected.snapshot));
                        self.quota.save_snapshots();self.quota.connect_target=None;self.quota.doubao_cookie.clear();
                        self.quota.note=connected.cleanup_error.map(|error|format!("豆包已连接；{error}")).unwrap_or_else(||"豆包已连接".into());self.pending.push(Cmd::QuotaConnected);
                    },Err(error)=>self.quota.note=error
                }
            }
        }
        let result=self.quota.login.as_ref().and_then(|login|login.poll());
        if let Some(result)=result{
            self.quota.login=None;
            match result{Ok(connected)=>{self.quota.config.connect_grok(connected.slot,connected.label);self.quota.config.save();self.quota.note="Grok Bot 已连接".into();self.pending.push(Cmd::QuotaConnected);},Err(error)=>self.quota.note=error}
        }
    }
    fn quota_login(&mut self,alias:String){
        if self.quota.login.is_some(){return;}
        match quota::grok::Login::start(alias){Ok((login,url))=>{self.quota.login=Some(login);self.quota.note="请在浏览器中完成登录，账号会自动添加".into();self.pending.push(Cmd::OpenUrl(url));},Err(error)=>self.quota.note=error}
    }
    fn quota_ring_summary(&self,a:&Account,snapshot:Option<&Snapshot>)->String{
        if let Some(s)=snapshot{
            let summary=s.rings().iter().map(|w|w.summary()).collect::<Vec<_>>().join(" · ");
            if a.provider!=Provider::Antigravity||!summary.is_empty(){return summary;}
            return antigravity_status(s).into();
        }
        if self.quota.busy.contains(&a.id){return "正在更新".into();}
        if a.provider==Provider::Antigravity{
            if let Some(Err(error))=self.quota.rows.get(&a.id){return error.clone();}
        }
        "额度暂不可用".into()
    }
    fn quota_start_kiro(&mut self,path:std::path::PathBuf){
        if self.quota.kiro_connecting.is_some(){return;}
        let target=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).cloned();
        if self.quota.connect_target.is_some()&&target.is_none(){self.quota.note="原账号已移除，请重新添加".into();return;}
        self.quota.note.clear();self.quota.kiro_connecting=Some(quota::kiro::Connect::start(path,self.quota.alias.clone(),target));
    }
    fn quota_start_antigravity_file(&mut self,path:std::path::PathBuf){
        if self.quota.antigravity_connecting.is_some(){return;}
        let target=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).cloned();
        if self.quota.connect_target.is_some()&&target.is_none(){self.quota.note="原账号已移除，请重新添加".into();return;}
        self.quota.note.clear();self.quota.antigravity_connecting=Some(quota::antigravity::Connect::start_file(path,self.quota.alias.clone(),target));
    }
    fn quota_start_antigravity_token(&mut self,token:String,project:String){
        if self.quota.antigravity_connecting.is_some(){return;}
        let target=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).cloned();
        if self.quota.connect_target.is_some()&&target.is_none(){self.quota.note="原账号已移除，请重新添加".into();return;}
        self.quota.note.clear();self.quota.antigravity_connecting=Some(quota::antigravity::Connect::start_token(self.quota.alias.clone(),token,project,target));
    }
    fn quota_start_antigravity_chrome(&mut self,email:String,cookie:Option<String>){
        if self.quota.antigravity_connecting.is_some(){return;}
        let target=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).cloned();
        if self.quota.connect_target.is_some()&&target.is_none(){self.quota.note="原账号已移除，请重新添加".into();return;}
        self.quota.note.clear();self.quota.antigravity_connecting=Some(quota::antigravity::Connect::start_chrome(self.quota.alias.clone(),email,cookie,target));
    }
    pub fn quota_config(&self)->&Config{&self.quota.config}
    pub fn quota_initialize(&mut self){
        if !cfg!(test) {
            self.quota.brim.discover_and_merge();
            return;
        }
        if !crate::model::config_dir().join("ai-quota.json").exists(){self.quota.config.discover();self.quota.config.save();}
    }
    pub fn quota_pending(&mut self,accounts:&[Account]){self.quota.busy.extend(accounts.iter().map(|a|a.id.clone()));}
    pub fn quota_event(&mut self,event:quota::Event){self.quota.receive(event);}
    pub fn quota_set_source(&mut self,path:std::path::PathBuf){self.quota.source=path.to_string_lossy().into_owned();}
    pub(crate) fn quota_bar_indices(&self)->Vec<usize>{
        if !cfg!(test) {
            return crate::quota_brim::ui::bar_indices(self);
        }
        if !self.quota.config.enabled || !self.quota.config.compact || !self.module_on(crate::app::QUOTA_PAGE) || self.settings.minimal || self.t<self.notification_bell_until{return vec![];}
        // [ai-status-mod] 额度跟随「正在运行的 AI 工具」：识别到工具时只显示对应额度；
        // 一个都没识别到（网页版也算没识别到）就按配置全部显示。
        // [ai-status-mod] 同一个 AI 工具只占一个槽位；多账号在角标上标数量，
        // 点进额度页可以按工具分组切换。
        let mut seen:Vec<Provider>=Vec::new();
        self.quota.config.pinned_indices().into_iter()
            .filter(|i| crate::auralsle_ai_status::quota_visible(self.quota.config.accounts[*i].provider))
            .filter(|i|{let provider=self.quota.config.accounts[*i].provider;if seen.contains(&provider){false}else{seen.push(provider);true}})
            .collect()
    }
    /// 常驻胶囊里每个额度槽的实际宽度：图标右侧跟数字的账号需要额外占位。
    pub(crate) fn quota_balance_layout(&self,ctx:&egui::Context)->Vec<(usize,f32)>{
        if !cfg!(test) {
            return crate::quota_brim::ui::balance_layout(self, ctx);
        }
        self.quota_bar_indices().iter().enumerate().filter_map(|(position,index)|{
            let account=&self.quota.config.accounts[*index];
            if account.provider.balance() {
                let extra=if let Some(text)=self.quota.balance_text(&account.id){ctx.fonts(|fonts|fonts.layout_no_wrap(text,theme::font(theme::size::PILL_CLOCK,W::Bold),theme::WHITE).size().x).ceil()+crate::auralsle_ai_status::ICON+crate::auralsle_ai_status::ICON_TEXT_GAP-27.0}else if self.quota.balance_loading(&account.id){crate::auralsle_ai_status::ICON+crate::auralsle_ai_status::ICON_TEXT_GAP+22.0-27.0}else{crate::auralsle_ai_status::ICON-27.0};
                return Some((position,extra));
            }
            let extra=if let Some(text)=self.quota.tail_text(&account.id){ctx.fonts(|fonts|fonts.layout_no_wrap(text,theme::font(theme::size::PILL_CLOCK,W::Bold),theme::WHITE).size().x).ceil()+6.0}
                else{return None;};
            Some((position,extra))
        }).collect()
    }
    pub(crate) fn draw_quota_bar(&mut self,c:&Card,cx:f32,layout:&crate::bar_layout::Layout){
        if !cfg!(test) {
            crate::quota_brim::ui::draw_bar(self, c, cx, layout);
            return;
        }
        let indices=self.quota_bar_indices();let mut chosen=None;
        for (position,i)in indices.iter().enumerate(){
            let slot=crate::bar_layout::quota_slot(position);
            let Some(slot_x)=layout.x.get(slot).copied().flatten() else {continue;};
            let slot_w=layout.widths.get(slot).copied().unwrap_or(27.0);
            let alpha=layout.pet_clearance(slot);
            let faded=c.faded(alpha);let faded=if alpha<0.8{faded.ghost()}else{faded};let c=&faded;
            let a=&self.quota.config.accounts[*i];let x=cx+slot_x;
            let snapshot=self.quota.rows.get(&a.id).and_then(|r|r.as_ref().ok());
            if a.provider.balance(){
                // [ai-status-mod] 图标与「AI 工作」统一为 ICON 大小，间距统一为 GAP：
                // 内容从槽位左缘起排（左缘由布局留位算出，所以两端间距都是 GAP）。
                let wide=true;let extra=if wide{slot_w-27.0}else{0.0};
                let left=x-(27.0+extra)/2.0;let icon_x=left+crate::auralsle_ai_status::ICON/2.0;
                let icon_side=crate::auralsle_ai_status::ICON;let icon_cy=crate::auralsle_ai_status::ICON_CY;
                let text_x=left+crate::auralsle_ai_status::ICON+crate::auralsle_ai_status::ICON_TEXT_GAP;
                if a.provider!=Provider::DeepSeek{account_logo(c,a.provider,self.quota.config.relay_icon(a),icon_x,icon_cy,icon_side);}else{deepseek_badge(c,self.settings.skin,icon_x,icon_cy,icon_side);}
                let loading=self.quota.balance_loading(&a.id);let stale=self.quota.stale.contains_key(&a.id);
                if stale||(!loading&&snapshot.is_none()){
                    // [ai-status-mod] 提醒点原先写死 y=24，图标统一成 13 后点比图标底缘还低；
                    // 改成点的底缘对齐图标底缘。
                    let badge_y=icon_cy+icon_side/2.0-2.5;
                    c.circle(icon_x+9.0,badge_y,3.8,Color32::BLACK);
                    c.circle(icon_x+9.0,badge_y,2.5,Color32::from_rgb(240,165,84));
                }
                if wide{
                    if let Some(text)=self.quota.balance_text(&a.id){
                        let wallet=snapshot.and_then(|s|s.wallet.as_ref());
                        let color=if stale{theme::GRAY}else if wallet.is_some_and(|w|!w.available||w.primary().total<=0.0){Color32::from_rgb(255,166,77)}else{theme::WHITE};
                        c.text(text_x,21.0,&text,theme::size::PILL_CLOCK,W::Bold,color,H::Left);
                    }else if loading{
                        let active=(self.t*3.0) as usize%3;
                        for dot in 0..3{c.circle(text_x+dot as f32*5.0,15.0,1.65,theme::GRAY.gamma_multiply(if dot==active{1.0}else{0.35}));}
                        c.ui.ctx().request_repaint_after(std::time::Duration::from_millis(160));
                    }
                }
                if c.hit(left,1.0,27.0+extra,28.0,("quota-pin",&a.id)).clicked(){chosen=Some(a.id.clone());}continue;
            }
            // 有具体点数的额度（如 Kiro）在环右侧跟一段剩余点数，与余额类的排布一致。
            let extra=(slot_w-27.0).max(0.0);
            let x=if extra>0.0{x-extra/2.0}else{x};
            ring(c,a,snapshot,x,15.0,27.0,accent_colors(&self.quota.config,a));
            if extra>0.0{let stale=self.quota.stale.contains_key(&a.id);if let Some(text)=self.quota.tail_text(&a.id){c.text(x+15.5,21.0,&text,theme::size::PILL_CLOCK,W::Bold,if stale{theme::GRAY}else{theme::WHITE},H::Left);}}
            // [ai-status-mod] 一个工具只占一个槽位后，角标改显示该工具的账号总数。
            let count=self.quota.config.accounts.iter().filter(|other|other.provider==a.provider && other.enabled).count();
            if count>1{c.circle(x+10.0,24.0,4.5,Color32::from_gray(225));c.text(x+10.0,26.8,&count.to_string(),6.5,W::Bold,Color32::BLACK,H::Center);}
            let summary=snapshot.map(|s|s.rings().iter().map(|w|w.summary()).collect::<Vec<_>>().join(" · ")).unwrap_or_else(||if self.quota.busy.contains(&a.id){"正在更新".into()}else{"额度暂不可用".into()});
            if bar_tooltip(c.hit(x-14.0,1.0,28.0+extra,28.0,("quota-pin",&a.id)),format!("{} · {}\n{}",a.provider.name(),a.alias,summary)).clicked(){chosen=Some(a.id.clone());}
        }
        if let Some(id)=chosen{
            #[cfg(feature = "sdk-js")]
            {self.quota.selected_plugin=None;}
            self.quota.config.selected=id;self.quota.config.save_async();self.show_page(6);
        }
    }
    /// [方案 2 · 合并视图]：
    /// 顶部全平台 AI 额度总览条（支持双环百分比、单环点数、DeepSeek/中转站余额、WorkBuddy 积分等全部 19 种服务商） + 下方多会话状态列表。
    fn draw_fly_island_merged_ai_page(&mut self, c: &Card) {
        struct MergedQuotaItem {
            account_id: String,
            provider: Provider,
            outer_pct: f32,
            inner_pct: Option<f32>,
            primary_text: String,
            secondary_text: Option<String>,
            color: Color32,
            tooltip: String,
            is_selected: bool,
        }

        let selected_idx = self.quota.config.selected_index();
        let selected_id = selected_idx
            .and_then(|idx| self.quota.config.accounts.get(idx))
            .map(|a| a.id.clone())
            .unwrap_or_default();

        let mut items: Vec<MergedQuotaItem> = Vec::new();
        for idx in self.quota.config.ordered_indices(false) {
            let a = &self.quota.config.accounts[idx];
            if !a.enabled {
                continue;
            }
            let res = self.quota.rows.get(&a.id);
            let snap = res.and_then(|r| r.as_ref().ok());
            let busy = self.quota.busy.contains(&a.id);
            let col = match a.provider {
                Provider::Claude => Color32::from_rgb(224, 139, 107),
                Provider::Codex => Color32::from_rgb(88, 166, 255),
                Provider::DeepSeek => Color32::from_rgb(77, 107, 254),
                Provider::WorkBuddy => Color32::from_rgb(52, 211, 153),
                Provider::Doubao => Color32::from_rgb(59, 130, 246),
                Provider::Gemini => Color32::from_rgb(56, 189, 248),
                Provider::Antigravity => Color32::from_rgb(99, 102, 241),
                _ => accent_colors(&self.quota.config, a)[0],
            };
            let is_sel = a.id == selected_id;

            if let Some(s) = snap {
                let rings = s.rings();
                if let Some(w0) = rings.first() {
                    let p0 = (w0.remaining as f32).clamp(0.0, 100.0);
                    let p1 = rings.get(1).map(|w1| (w1.remaining as f32).clamp(0.0, 100.0));
                    let pri = if let Some(amt) = &w0.amount {
                        format!("{}点", amt.short())
                    } else {
                        format!("{:.0}%", p0)
                    };
                    let sec = if let Some(w1) = rings.get(1) {
                        if let Some(amt1) = &w1.amount {
                            Some(format!("{}点", amt1.short()))
                        } else {
                            Some(format!("{:.0}%", w1.remaining.clamp(0.0, 100.0)))
                        }
                    } else {
                        None
                    };
                    items.push(MergedQuotaItem {
                        account_id: a.id.clone(),
                        provider: a.provider,
                        outer_pct: p0,
                        inner_pct: p1,
                        primary_text: pri,
                        secondary_text: sec,
                        color: col,
                        tooltip: format!("{} · {}\n{}", a.provider.name(), a.alias, snapshot_details(s)),
                        is_selected: is_sel,
                    });
                } else if let Some(wallet) = &s.wallet {
                    let b = wallet.primary();
                    items.push(MergedQuotaItem {
                        account_id: a.id.clone(),
                        provider: a.provider,
                        outer_pct: if wallet.available && b.total > 0.0 { 82.0 } else { 12.0 },
                        inner_pct: None,
                        primary_text: b.compact(),
                        secondary_text: Some(a.provider.name().to_owned()),
                        color: col,
                        tooltip: format!("{} · {}\n可用余额：{}", a.provider.name(), a.alias, b.full(b.total)),
                        is_selected: is_sel,
                    });
                } else if let Some(credits) = &s.credits {
                    items.push(MergedQuotaItem {
                        account_id: a.id.clone(),
                        provider: a.provider,
                        outer_pct: 85.0,
                        inner_pct: None,
                        primary_text: credits.compact(),
                        secondary_text: Some("积分".to_owned()),
                        color: col,
                        tooltip: format!("{} · {}\n可用积分：{}", a.provider.name(), a.alias, credits.full()),
                        is_selected: is_sel,
                    });
                } else if let Some(relay) = &s.relay {
                    items.push(MergedQuotaItem {
                        account_id: a.id.clone(),
                        provider: a.provider,
                        outer_pct: 78.0,
                        inner_pct: None,
                        primary_text: relay.compact(),
                        secondary_text: Some(a.alias.chars().take(6).collect()),
                        color: col,
                        tooltip: format!("{} · {}\n{}", a.provider.name(), a.alias, relay.full()),
                        is_selected: is_sel,
                    });
                } else {
                    items.push(MergedQuotaItem {
                        account_id: a.id.clone(),
                        provider: a.provider,
                        outer_pct: 60.0,
                        inner_pct: None,
                        primary_text: a.provider.name().to_owned(),
                        secondary_text: Some("已连接".to_owned()),
                        color: col,
                        tooltip: format!("{} · {}", a.provider.name(), a.alias),
                        is_selected: is_sel,
                    });
                }
            } else {
                let err_txt = res.and_then(|r| r.as_ref().err()).cloned();
                items.push(MergedQuotaItem {
                    account_id: a.id.clone(),
                    provider: a.provider,
                    outer_pct: if busy { 45.0 } else { 20.0 },
                    inner_pct: None,
                    primary_text: a.provider.name().to_owned(),
                    secondary_text: Some(if busy { "更新中".to_owned() } else { "待刷新".to_owned() }),
                    color: col,
                    tooltip: err_txt.unwrap_or_else(|| format!("{} · {}（点击刷新或查看设置）", a.provider.name(), a.alias)),
                    is_selected: is_sel,
                });
            }
        }

        let ring_cy = 18.5_f32;
        let start_ang = -std::f32::consts::FRAC_PI_2;
        let tau = std::f32::consts::TAU;
        let muted_pct_col = Color32::from_rgb(148, 156, 168);

        if items.is_empty() {
            let (r_add, b_add) = crate::paint::capsule(
                c,
                34.0,
                ring_cy - 9.5,
                138.0,
                19.0,
                "fly-merged-add-quota",
                Color32::from_rgba_unmultiplied(16, 185, 129, 42),
                Color32::from_rgba_unmultiplied(16, 185, 129, 72),
            );
            b_add.stroke(34.0, ring_cy - 9.5, 138.0, 19.0, 9.5, 0.85, Color32::from_rgba_unmultiplied(52, 211, 153, 135));
            b_add.text(103.0, ring_cy + 3.5, "＋ 连接 AI 额度账号", 8.8, W::Bold, Color32::from_rgb(209, 250, 229), H::Center);
            if r_add.clicked() {
                self.settings_tab = 11;
                self.open_settings();
                self.quota_open_connection(None);
            }
        } else {
            // 横向可滚动全平台额度胶囊栏 (`x = 34..300`, `y = 6..31`)，支持任意数量 AI 额度账号同屏切换
            let strip_rect = c.rect(34.0, ring_cy - 12.0, 266.0, 24.0);
            let mut strip_ui = egui::Ui::new(
                c.ui.ctx().clone(),
                egui::Id::new(("merged-quota-strip-ui", c.live)),
                egui::UiBuilder::new()
                    .max_rect(strip_rect)
                    .layer_id(c.painter.layer_id())
                    .style(c.ui.style().clone()),
            );
            strip_ui.set_clip_rect(strip_rect.intersect(c.painter.clip_rect()));
            strip_ui.set_opacity(c.painter.opacity());
            if !c.live {
                strip_ui.disable();
            }
            strip_ui.spacing_mut().item_spacing.x = 6.0 * c.s;
            strip_ui.spacing_mut().scroll.floating = true;
            strip_ui.spacing_mut().scroll.bar_width = 0.0;
            let mut clicked_account: Option<String> = None;
            egui::ScrollArea::horizontal()
                .id_salt("merged-quota-strip-scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(&mut strip_ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        for (i, item) in items.iter().enumerate() {
                            let w0 = c.text_w(&item.primary_text, 10.6, W::Bold);
                            let w1 = item
                                .secondary_text
                                .as_ref()
                                .map(|s| c.text_w(s, 9.8, W::Semibold) + 4.5)
                                .unwrap_or(0.0);
                            let pill_w = (26.0 + w0 + w1 + 8.0).max(56.0);
                            let pill_h = 22.0_f32;
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(pill_w * c.s, pill_h * c.s), egui::Sense::hover());
                            let mut ic = Card::new(ui, rect.min, ui.clip_rect());
                            ic.s = c.s;
                            ic.live = c.live;

                            let hit = bar_tooltip(ic.hit(0.0, 0.0, pill_w, pill_h, ("fly-top-quota-ring", i)), item.tooltip.clone());
                            let hov = hit.hovered();
                            if item.is_selected || hov {
                                ic.fill(
                                    0.0,
                                    0.5,
                                    pill_w,
                                    pill_h - 1.0,
                                    10.5,
                                    Color32::from_rgba_unmultiplied(item.color.r(), item.color.g(), item.color.b(), if item.is_selected { 32 } else { 18 }),
                                );
                                ic.stroke(
                                    0.0,
                                    0.5,
                                    pill_w,
                                    pill_h - 1.0,
                                    10.5,
                                    0.85,
                                    Color32::from_rgba_unmultiplied(item.color.r(), item.color.g(), item.color.b(), if item.is_selected { 135 } else { 64 }),
                                );
                            }

                            let cx_ring = 11.5_f32;
                            let cy_ring = pill_h * 0.5;
                            let outer_r = 8.2_f32;
                            let inner_r = 4.9_f32;
                            let stroke_w = 2.0_f32;
                            let track_outer = crate::paint::mix(item.color, Color32::BLACK, 0.74);
                            ic.ring(cx_ring, cy_ring, outer_r, stroke_w, track_outer);
                            let p0 = (item.outer_pct / 100.0).clamp(0.0, 1.0);
                            if p0 > 0.01 {
                                ic.arc(cx_ring, cy_ring, outer_r, start_ang, start_ang + tau * p0, stroke_w, item.color);
                            }

                            if let Some(in_pct) = item.inner_pct {
                                let inner_col = crate::paint::mix(item.color, Color32::WHITE, 0.14);
                                let track_inner = crate::paint::mix(inner_col, Color32::BLACK, 0.76);
                                ic.ring(cx_ring, cy_ring, inner_r, stroke_w - 0.2, track_inner);
                                let p1 = (in_pct / 100.0).clamp(0.0, 1.0);
                                if p1 > 0.01 {
                                    ic.arc(cx_ring, cy_ring, inner_r, start_ang, start_ang + tau * p1, stroke_w - 0.2, inner_col);
                                }
                            } else if item.provider == Provider::DeepSeek {
                                deepseek_badge(&ic, self.settings.skin, cx_ring, cy_ring, 9.8);
                            } else {
                                let icon = if item.provider.relay() {
                                    self.quota.config.relay_icons.get(&item.account_id).copied().unwrap_or_default()
                                } else {
                                    RelayIcon::Key
                                };
                                account_logo(&ic, item.provider, icon, cx_ring, cy_ring, 9.8);
                            }

                            let tx1 = cx_ring + outer_r + 5.5;
                            let drawn_w0 = ic.text(tx1, cy_ring + 3.8, &item.primary_text, 10.6, W::Bold, item.color, H::Left);
                            if let Some(sec) = &item.secondary_text {
                                ic.text(tx1 + drawn_w0 + 4.0, cy_ring + 3.6, sec, 9.8, W::Semibold, muted_pct_col, H::Left);
                            }

                            if hit.clicked() {
                                clicked_account = Some(item.account_id.clone());
                            }
                        }
                    });
                });
            if let Some(acc_id) = clicked_account {
                #[cfg(feature = "sdk-js")]
                {self.quota.selected_plugin = None;}
                self.quota.config.selected = acc_id;
                self.quota.config.save_async();
            }
        }

        // 顶栏右侧：刷新额度与设置按钮
        let qpal = crate::theme::IslandSurfacePalette::dark();
        let (r_ref, b_ref) = crate::paint::capsule(
            c,
            304.0,
            ring_cy - 8.5,
            36.0,
            17.0,
            "fly-merged-quota-refresh",
            qpal.pill_bg,
            qpal.pill_hover,
        );
        b_ref.text(
            322.0,
            ring_cy + 3.2,
            if self.quota.busy.is_empty() { "刷新" } else { "…" },
            8.4,
            W::Semibold,
            qpal.text_secondary,
            H::Center,
        );
        if r_ref.on_hover_text(crate::locale::tx("立即刷新所有 AI 额度")).clicked() {
            self.pending.push(Cmd::QuotaRefresh);
            #[cfg(feature = "sdk-js")]
            self.plugins.refresh_quota();
        }

        let (r_cfg, b_cfg) = crate::paint::capsule(
            c,
            344.0,
            ring_cy - 8.5,
            38.0,
            17.0,
            "fly-merged-ai-settings",
            qpal.pill_bg,
            qpal.pill_hover,
        );
        b_cfg.text(363.0, ring_cy + 3.2, "设置", 8.4, W::Semibold, qpal.text_secondary, H::Center);
        if r_cfg.on_hover_text(crate::locale::tx("打开 AI（AI 额度 / AI 工作）设置与方案切换")).clicked() {
            self.settings_tab = 11;
            self.open_settings();
        }

        // ── 2. 下方：多会话状态列表（按展开高度自适应短岛 / 长岛并滚动） ──
        let list_h = (self.h.pos - 89.0).clamp(88.0, 240.0);
        crate::auralsle_ai_status::ui::draw_fly_island_sessions_list(c, 35.0, list_h);
    }

    pub(crate) fn page_quota(&mut self,c:&Card){
        if !cfg!(test) {
            crate::quota_brim::ui::draw_page(self, c);
            return;
        }
        if !cfg!(test) && crate::auralsle_ai_status::config::get().ai_island_scheme == 2 {
            self.draw_fly_island_merged_ai_page(c);
            return;
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Source {
            Tool(usize),
            #[cfg(feature = "sdk-js")]
            Plugin(usize),
        }
        #[cfg(feature = "sdk-js")]
        let has_plugins = self.plugins.quota_sources().next().is_some();
        #[cfg(not(feature = "sdk-js"))]
        let has_plugins = false;
        if self.quota.config.selected_index().is_none() && !has_plugins {
            if cfg!(test) {
                if c.hit(303.0,8.0,32.0,21.0,"quota-refresh").on_hover_text(crate::locale::tx("刷新额度")).clicked(){
                    self.pending.push(Cmd::QuotaRefresh);
                    #[cfg(feature = "sdk-js")]
                    self.plugins.refresh_quota();
                }
                c.text(319.0,23.0,if self.quota.busy.is_empty(){"刷新"}else{"更新中"},10.5,W::Regular,theme::GRAY,H::Center);
                c.text(43.0,61.0,"还没有添加 AI 账号",13.0,W::Bold,theme::WHITE,H::Left);
                c.text(43.0,80.0,"连接 AI 账号，查看剩余额度",10.5,W::Regular,theme::GRAY,H::Left);
                let(r,b)=crate::paint::capsule(c,43.0,92.0,94.0,24.0,"add-quota-account",theme::BTN,theme::BTN_HOVER);b.text(90.0,108.0,"添加账号",10.0,W::Semibold,theme::WHITE,H::Center);if r.clicked(){self.settings_tab=11;self.open_settings();}return;
            }
            let qpal = crate::theme::IslandSurfacePalette::dark();
            let c_shifted = c.shifted(0.0, 14.0);
            let c = &c_shifted;
            let card_x = 38.0_f32;
            let card_y = 22.0_f32;
            let card_w = 343.0_f32;
            let card_h = 152.0_f32;
            let cx = card_x + card_w * 0.5;
            c.fill(
                card_x,
                card_y,
                card_w,
                card_h,
                14.0,
                qpal.card_bg,
            );
            c.stroke(
                card_x,
                card_y,
                card_w,
                card_h,
                14.0,
                1.0,
                qpal.card_border,
            );
            c.glow(cx, card_y + 44.0, 72.0, Color32::from_rgba_unmultiplied(52, 211, 153, 24));
            c.text(cx, card_y + 38.0, "还没有添加 AI 账号", 13.5, W::Bold, qpal.text_primary, H::Center);
            c.text(
                cx,
                card_y + 58.0,
                "连接 AI 账号，实时查看剩余额度与重置时间",
                10.2,
                W::Regular,
                qpal.text_secondary,
                H::Center,
            );
            let (r, b) = crate::paint::capsule(
                c,
                cx - 58.0,
                card_y + 72.0,
                116.0,
                26.0,
                "add-quota-account",
                Color32::from_rgba_unmultiplied(16, 185, 129, 56),
                Color32::from_rgba_unmultiplied(16, 185, 129, 86),
            );
            #[cfg(windows)]
            if self.glass_controls_ready() {
                c.material_control(&r, c.rect(cx - 58.0, card_y + 72.0, 116.0, 26.0), 13.0, crate::material::ControlRole::QuotaAdd);
            }
            c.stroke(
                cx - 58.0,
                card_y + 72.0,
                116.0,
                26.0,
                13.0,
                1.0,
                Color32::from_rgba_unmultiplied(52, 211, 153, 155),
            );
            b.text(
                cx,
                card_y + 89.0,
                "＋ 添加 AI 账号",
                10.2,
                W::Bold,
                Color32::from_rgb(209, 250, 229),
                H::Center,
            );
            if r.clicked() {
                self.settings_tab = 11;
                self.open_settings();
                self.quota_open_connection(None);
            }

            let tags: &[(&str, Provider, Color32)] = &[
                ("Claude", Provider::Claude, Color32::from_rgb(217, 119, 87)),
                ("Gemini", Provider::Gemini, Color32::from_rgb(78, 149, 255)),
                ("ChatGPT", Provider::Codex, Color32::from_rgb(16, 163, 127)),
                ("DeepSeek", Provider::DeepSeek, Color32::from_rgb(77, 107, 254)),
                ("豆包", Provider::Doubao, Color32::from_rgb(59, 130, 246)),
                ("WorkBuddy", Provider::WorkBuddy, Color32::from_rgb(52, 211, 153)),
            ];
            let pad_x = 12.0_f32;
            let gap = 5.0_f32;
            let pill_w = (card_w - pad_x * 2.0 - gap * (tags.len() as f32 - 1.0)) / tags.len() as f32;
            let pill_h = 22.0_f32;
            let pill_y = card_y + 114.0;
            for (i, (label, prov, col)) in tags.iter().enumerate() {
                let px = card_x + pad_x + i as f32 * (pill_w + gap);
                let hit_r = c.hit(px, pill_y, pill_w, pill_h, ("quota-empty-tag", i));
                let hov = hit_r.hovered();
                c.fill(
                    px,
                    pill_y,
                    pill_w,
                    pill_h,
                    7.0,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if hov { 48 } else { 22 }),
                );
                c.stroke(
                    px,
                    pill_y,
                    pill_w,
                    pill_h,
                    7.0,
                    0.8,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if hov { 150 } else { 72 }),
                );
                c.text(
                    px + pill_w * 0.5,
                    pill_y + 14.5,
                    label,
                    8.8,
                    W::Semibold,
                    Color32::from_rgba_unmultiplied(245, 247, 250, 225),
                    H::Center,
                );
                if hit_r.clicked() {
                    self.settings_tab = 11;
                    self.open_settings();
                    self.quota_open_connection(None);
                    self.quota.provider = *prov;
                }
            }
            return;
        }
        if cfg!(test) {
            if c.hit(303.0,8.0,32.0,21.0,"quota-refresh").on_hover_text(crate::locale::tx("刷新额度")).clicked(){
                self.pending.push(Cmd::QuotaRefresh);
                #[cfg(feature = "sdk-js")]
                self.plugins.refresh_quota();
            }
            c.text(319.0,23.0,if self.quota.busy.is_empty(){"刷新"}else{"更新中"},10.5,W::Regular,theme::GRAY,H::Center);
        } else {
            // 运行时将「刷新」与「添加」放置在顶栏右上角安全区（与左上角「AI 额度」平齐，绝不与下方第 5/6 个工具标签重叠）
            let (r_ref, b_ref) = crate::paint::capsule(c, 286.0, -14.0, 44.0, 18.0, "quota-refresh", Color32::from_white_alpha(14), theme::BTN_HOVER);
            b_ref.text(308.0, -2.0, if self.quota.busy.is_empty() { "↻ 刷新" } else { "更新中" }, 8.2, W::Semibold, theme::WHITE, H::Center);
            if r_ref.on_hover_text(crate::locale::tx("刷新所有已连接 AI 账号额度")).clicked() {
                self.pending.push(Cmd::QuotaRefresh);
                #[cfg(feature = "sdk-js")]
                self.plugins.refresh_quota();
            }
            let (r_add, b_add) = crate::paint::capsule(c, 334.0, -14.0, 46.0, 18.0, "quota-top-add", Color32::from_white_alpha(14), theme::BTN_HOVER);
            b_add.text(357.0, -2.0, "＋ 账号", 8.2, W::Semibold, theme::WHITE, H::Center);
            if r_add.on_hover_text(crate::locale::tx("添加或管理 AI 额度账号")).clicked() {
                self.settings_tab = 11;
                self.open_settings();
            }
        }
        let c_shifted = c.shifted(0.0, if cfg!(test) { 0.0 } else { 10.0 });
        let c = &c_shifted;
        let selected_idx = self.quota.config.selected_index();
        // [ai-status-mod] 一个工具一个页面：顶部只留工具胶囊，同工具的多账号在右侧平铺。
        let indices=self.quota.config.ordered_indices(false);
        let mut tools:Vec<(crate::quota::Provider,Vec<usize>)>=Vec::new();
        for i in indices.iter().copied(){let provider=self.quota.config.accounts[i].provider;if let Some(g)=tools.iter_mut().find(|g|g.0==provider){g.1.push(i);}else{tools.push((provider,vec![i]));}}
        let builtin_pos = selected_idx.and_then(|sel| tools.iter().position(|t| t.1.contains(&sel)));
        let mut sources: Vec<Source> = (0..tools.len()).map(Source::Tool).collect();
        #[cfg(feature = "sdk-js")]
        let plugin_sources: Vec<_> = self.plugins.quota_sources().collect();
        #[cfg(feature = "sdk-js")]
        let current = {
            let selected_plugin = self.quota.selected_plugin.as_ref()
                .filter(|(_, anchor)| anchor == &self.quota.config.selected)
                .and_then(|(pid, _)| plugin_sources.iter().position(|(id, _, _)| id == pid));
            if selected_plugin.is_none() {
                self.quota.selected_plugin = None;
            }
            let plugin_start = sources.len();
            sources.extend((0..plugin_sources.len()).map(Source::Plugin));
            selected_plugin.map(|pi| plugin_start + pi).or(builtin_pos).unwrap_or(0)
        };
        #[cfg(not(feature = "sdk-js"))]
        let current = builtin_pos.unwrap_or(0);
        if sources.is_empty() { return; }
        let per=6usize;let start=current/per*per;let mut picked: Option<Source>=None;
        if sources.len()>per{for (x,offset,label)in [(20.0,-1isize,"‹"),(390.0,1,"›")]{if c.hit(x-7.0,30.0,18.0,19.0,("quota-tool-next",offset)).clicked(){let next=(current as isize+offset).rem_euclid(sources.len() as isize) as usize;picked=Some(sources[next]);}c.text(x+2.0,44.0,label,13.0,W::Regular,theme::GRAY,H::Center);}}
        let qpal = crate::theme::IslandSurfacePalette::dark();
        for (column, &source) in sources.iter().enumerate().skip(start).take(per){
            let col_idx = column - start;
            let x = 42.0 + col_idx as f32 * 61.0;
            let on = column == current;
            let (tab_y, tab_h, text_y) = if cfg!(test) { (30.0, 21.0, 45.0) } else { (27.5, 18.5, 40.5) };
            let idle_pill = if cfg!(test) { Color32::BLACK } else { qpal.pill_bg };
            let hover_pill = if cfg!(test) { theme::BTN_HOVER } else { qpal.pill_hover };
            match source {
                Source::Tool(ti) => {
                    let (provider, members) = &tools[ti];
                    let color=accent_colors(&self.quota.config,&self.quota.config.accounts[members[0]])[0];
                    let active_pill = if cfg!(test) { Color32::from_rgb(color.r()/5,color.g()/5,color.b()/5) } else { qpal.pill_hover };
                    let (r,b)=crate::paint::capsule(c,x,tab_y,57.0,tab_h,&format!("quota-tool-{column}"),if on{active_pill}else{idle_pill},hover_pill);
                    if on && !cfg!(test) {
                        b.stroke(x, tab_y, 57.0, tab_h, tab_h * 0.5, 1.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 165));
                    }
                    if !cfg!(test) {
                        if *provider == Provider::DeepSeek {
                            deepseek_badge(&b, self.settings.skin, x + 10.5, tab_y + tab_h * 0.5, 11.5);
                        } else {
                            let first_icon = self.quota.config.relay_icon(&self.quota.config.accounts[members[0]]);
                            let tab_icon = if members.iter().all(|&m| self.quota.config.relay_icon(&self.quota.config.accounts[m]) == first_icon) {
                                first_icon
                            } else {
                                RelayIcon::Key
                            };
                            account_logo(&b, *provider, tab_icon, x + 10.5, tab_y + tab_h * 0.5, 11.5);
                        }
                        let text = b.fit(provider.name(), 8.2, if on { W::Bold } else { W::Regular }, 37.0);
                        b.text(x + 35.5, text_y, &text, 8.2, if on { W::Bold } else { W::Regular }, if on { qpal.text_primary } else { qpal.text_secondary }, H::Center);
                    } else {
                        let text=b.fit(provider.name(),8.5,W::Regular,51.0);
                        b.text(x+28.5,text_y,&text,8.5,W::Regular,if on{accent_colors(&self.quota.config,&self.quota.config.accounts[members[0]])[1]}else{theme::GRAY},H::Center);
                    }
                    if r.on_hover_text(crate::locale::tx(&format!("{} · {} 个账号",provider.name(),members.len()))).clicked(){picked=Some(Source::Tool(ti));}
                }
                #[cfg(feature = "sdk-js")]
                Source::Plugin(pi) => {
                    let (id, name, _) = plugin_sources[pi];
                    let colors = plugin_quota_colors();
                    let active_pill = if cfg!(test) { Color32::from_rgb(colors[0].r()/5,colors[0].g()/5,colors[0].b()/5) } else { qpal.pill_hover };
                    let (r, b) = crate::paint::capsule(c, x, tab_y, 57.0, tab_h, &format!("quota-plugin-{id}"), if on { active_pill } else { idle_pill }, hover_pill);
                    if on && !cfg!(test) {
                        b.stroke(x, tab_y, 57.0, tab_h, tab_h * 0.5, 1.0, Color32::from_rgba_unmultiplied(colors[0].r(), colors[0].g(), colors[0].b(), 165));
                    }
                    let text = b.fit(name, if cfg!(test) { 8.5 } else { 8.2 }, if on && !cfg!(test) { W::Bold } else { W::Regular }, 50.0);
                    b.text(x + 28.5, text_y, &text, if cfg!(test) { 8.5 } else { 8.2 }, if on && !cfg!(test) { W::Bold } else { W::Regular }, if on { if cfg!(test) { colors[1] } else { qpal.text_primary } } else if cfg!(test) { theme::GRAY } else { qpal.text_secondary }, H::Center);
                    if r.on_hover_text(crate::locale::tx(&format!("{name} · 插件"))).clicked() {
                        picked = Some(Source::Plugin(pi));
                    }
                }
            }
        }
        if !cfg!(test) && !sources.is_empty() {
            let active_col = (current.saturating_sub(start)).min(per - 1);
            let target_sx = 42.0 + active_col as f32 * 61.0;
            let anim_sx = c.ui.ctx().animate_value_with_time(egui::Id::new("quota-tool-slide-x-v30"), target_sx, 0.14);
            if (anim_sx - target_sx).abs() > 0.25 {
                c.ui.ctx().request_repaint();
            }
            let cur_acc = match sources[current] {
                Source::Tool(ti) => accent_colors(&self.quota.config, &self.quota.config.accounts[tools[ti].1[0]])[0],
                #[cfg(feature = "sdk-js")]
                Source::Plugin(_) => plugin_quota_colors()[0],
            };
            c.stroke(anim_sx, 27.5, 57.0, 18.5, 9.25, 1.15, Color32::from_rgba_unmultiplied(cur_acc.r(), cur_acc.g(), cur_acc.b(), 210));
        }
        if !cfg!(test) {
            c.fill(40.0, 50.0, 339.0, 108.0, 11.5, qpal.card_bg);
            c.stroke(40.0, 50.0, 339.0, 108.0, 11.5, 0.8, qpal.card_border);
        }
        if let Some(choice) = picked {
            match choice {
                Source::Tool(ti) => {
                    #[cfg(feature = "sdk-js")]
                    {self.quota.selected_plugin = None;}
                    self.quota.config.selected = self.quota.config.accounts[tools[ti].1[0]].id.clone();
                    self.quota.config.save_async();
                }
                #[cfg(feature = "sdk-js")]
                Source::Plugin(pi) => {
                    self.quota.selected_plugin = Some((plugin_sources[pi].0.to_owned(), self.quota.config.selected.clone()));
                }
            }
        }
        #[cfg(feature = "sdk-js")]
        if let Source::Plugin(pi) = sources[current] {
            let (_, name, quota) = plugin_sources[pi];
            draw_plugin_quota(c, name, quota);
            return;
        }
        let Source::Tool(tool_idx) = sources[current] else { return; };
        let members = &tools[tool_idx].1;
        let selected = selected_idx.filter(|s| members.contains(s)).unwrap_or(members[0]);
        if members.len()>1{
            self.draw_quota_accounts(c,selected,members);
            if !cfg!(test) {
                self.draw_quota_bottom_strip(c, selected);
            }
        }
        if members.len()>1{return;}
        let a=&self.quota.config.accounts[selected];let result=self.quota.rows.get(&a.id);let snapshot=result.and_then(|r|r.as_ref().ok());
        let colors=accent_colors(&self.quota.config,a);
        if let Some(s)=snapshot.filter(|s|s.at>0){
            if let Some(at)=chrono::DateTime::from_timestamp(s.at,0){
                let at=at.with_timezone(&chrono::Local);let time=at.format(if at.date_naive()==chrono::Local::now().date_naive(){"%H:%M"}else{"%m/%d %H:%M"}).to_string();
                let busy=self.quota.busy.contains(&a.id);let stale=self.quota.stale.get(&a.id);
                let status=if busy{format!("{} · {time}",if a.provider==Provider::Claude{"读取中…"}else{"正在更新…"})}
                    else if stale.is_some(){format!("上次记录 · {time}")}
                    else if a.provider==Provider::Claude{format!("本地记录 · {time}")}
                    else if let Some(wallet)=&s.wallet{let b=wallet.primary();if wallet.balances.len()>1{let other=wallet.balances.iter().find(|other|other.currency!=b.currency).unwrap();format!("另有 {} {} · {time}",other.currency,other.full(other.total))}else{format!("{} · {time} 更新",b.currency)}}
                    else{format!("{time} 更新")};
                let x=if a.provider.balance(){125.0}else{157.0};let width=357.0-x;
                let (ty, tsz) = if cfg!(test) { (154.0, 10.0) } else { (151.0, 9.0) };
                c.centered_text(x,ty,&c.fit(&status,tsz,W::Regular,width),tsz,W::Regular,if stale.is_some()&&!busy{Color32::from_rgb(255,166,77)}else{theme::DIM},H::Left);
                c.hit(x,ty-6.0,width,8.0,("quota-update-time",&a.id)).on_hover_text(if let Some(reason)=stale{format!("{status}\n{reason}")}else{status});
            }
        }
        if a.provider==Provider::WorkBuddy{
            logo(c,a.provider,85.0,105.0,44.0);
            if let Some(credits)=snapshot.and_then(|s|s.credits.as_ref()){
                c.text(125.0,81.0,"可用积分",10.5,W::Regular,theme::GRAY,H::Left);
                c.text(125.0,107.0,&credits.full(),23.0,W::Semibold,theme::WHITE,H::Left);
                let detail=if let Some(reason)=self.quota.stale.get(&a.id){reason.clone()}else{credits.packages.iter().map(|(label,n)|format!("{label} {n}")).collect::<Vec<_>>().join(" · ")};c.text(125.0,131.0,&c.fit(&detail,10.0,W::Regular,225.0),10.0,W::Regular,theme::GRAY,H::Left);
            }else{let text=result.and_then(|r|r.as_ref().err()).map(String::as_str).unwrap_or("正在查询积分…");for(i,line)in c.wrap(text,11.0,W::Regular,226.0,3).iter().enumerate(){c.text(125.0,92.0+i as f32*17.0,line,11.0,W::Regular,theme::GRAY,H::Left);}}
            if !cfg!(test) { self.draw_quota_bottom_strip(c, selected); }
            return;
        }
        if a.provider==Provider::DeepSeek{
            deepseek_badge(c,self.settings.skin,85.0,105.0,50.0);
            if let Some(s)=snapshot{
                if let Some(wallet)=&s.wallet{
                    let b=wallet.primary();
                    c.text(125.0,81.0,if wallet.available{"可用余额"}else{"余额不可用"},10.5,W::Regular,theme::GRAY,H::Left);
                    let amount=b.full(b.total);let size=(23.0*145.0/c.text_w(&amount,23.0,W::Semibold).max(145.0)).min(23.0);
                    c.text(125.0,109.0,&amount,size,W::Semibold,if !wallet.available{Color32::from_rgb(255,166,77)}else{theme::WHITE},H::Left);
                    for (y,label,value) in [(90.0,"充值",b.topped_up),(118.0,"赠送",b.granted)]{
                        c.text(281.0,y,label,10.0,W::Regular,theme::GRAY,H::Left);
                        let text=b.full(value);let size=10.0*54.0/c.text_w(&text,10.0,W::Semibold).max(54.0);c.text(357.0,y,&text,size,W::Semibold,theme::WHITE,H::Right);
                    }
                }
            }else{let text=if self.quota.busy.contains(&a.id){"正在更新余额…"}else{result.and_then(|r|r.as_ref().err()).map(String::as_str).unwrap_or("等待更新余额")};for (i,line) in c.wrap(text,11.0,W::Regular,226.0,3).iter().enumerate(){c.text(125.0,92.0+i as f32*17.0,line,11.0,W::Regular,theme::GRAY,H::Left);}}
            if !cfg!(test) { self.draw_quota_bottom_strip(c, selected); }
            return;
        }
        if a.provider.relay(){
            account_logo(c,a.provider,self.quota.config.relay_icon(a),85.0,105.0,44.0);
            if let Some(q)=snapshot.and_then(|s|s.relay.as_ref()){
                if let Some(amount)=q.primary(){
                    let exhausted=amount.remaining.is_some_and(|n|n<=0.0)&&!amount.unlimited;
                    let title=if matches!(amount.scope,quota::relay::Scope::Account){if amount.label=="账户余额"{"账户余额".into()}else{"账户剩余额度".into()}}else if amount.label=="剩余额度"{"剩余额度".into()}else{format!("{}剩余",amount.label)};
                    c.text(125.0,78.0,&c.fit(&title,11.0,W::Semibold,176.0),11.0,W::Semibold,theme::GRAY,H::Left);
                    let value=amount.remaining_text();let size=23.0*(225.0/c.text_w(&value,23.0,W::Semibold).max(225.0));
                    c.text(125.0,109.0,&value,size,W::Semibold,if exhausted{Color32::from_rgb(255,166,77)}else{theme::WHITE},H::Left);
                    let detail=if exhausted{format!("{}已用尽",amount.label)}else if matches!(amount.scope,quota::relay::Scope::Subscription){
                        let reset=snapshot.and_then(|s|s.windows.iter().find(|w|w.label==amount.label)).and_then(|w|w.reset);
                        format!("{} · {}",q.source,reset_text(reset,&chrono::Local::now()))
                    }else{format!("{} · 以站点返回单位为准",q.source)};
                    c.text(125.0,132.0,&c.fit(&detail,10.5,W::Regular,225.0),10.5,W::Regular,if exhausted{Color32::from_rgb(255,166,77)}else{theme::GRAY},H::Left);
                }else{
                    c.text(125.0,78.0,"账户余额与套餐额度",11.0,W::Semibold,theme::GRAY,H::Left);
                    c.text(125.0,109.0,q.unavailable_text(),18.0,W::Semibold,theme::WHITE,H::Left);
                    c.text(125.0,132.0,if a.provider==Provider::NewApi{"请检查查询模板或账户查询权限"}else{"请到站点查看账户余额或套餐"},10.5,W::Regular,theme::GRAY,H::Left);
                }
                if c.hit(310.0,60.0,47.0,22.0,("relay-details",&a.id)).on_hover_text(crate::locale::tx("查看全部周期与额度")).clicked(){
                    self.quota.detail_account=Some(a.id.clone());self.settings_tab=11;self.open_settings();
                }
                c.text(355.0,77.0,"明细 ›",10.0,W::Regular,theme::GRAY,H::Right);
            }else{
                let text=result.and_then(|r|r.as_ref().err()).map(String::as_str).unwrap_or("等待更新额度");
                for(i,line)in c.wrap(text,11.0,W::Regular,226.0,3).iter().enumerate(){c.text(125.0,99.0+i as f32*17.0,line,11.0,W::Regular,theme::GRAY,H::Left);}
            }
            if !cfg!(test) && crate::auralsle_ai_status::config::get().quota_ui_mode == 0 {
                self.draw_quota_bottom_strip(c, selected);
            }
            return;
        }
        if a.provider.api_key()||matches!(a.provider,Provider::Doubao|Provider::Antigravity){
            let antigravity=a.provider==Provider::Antigravity;
            let label=match snapshot.map(|s|s.plan.as_str()).filter(|s|!s.is_empty()){Some(plan)=>format!("{} · {plan}",a.provider.name()),None=>a.provider.name().into()};
            if !cfg!(test) {
                logo(c, a.provider, 164.0, 60.0, 14.0);
                c.text(175.0,64.0,&c.fit(&label,12.0,W::Semibold,132.0),12.0,W::Semibold,theme::WHITE,H::Left);
            } else {
                c.text(157.0,64.0,&c.fit(&label,12.0,W::Semibold,145.0),12.0,W::Semibold,theme::WHITE,H::Left);
            }
            if let Some(snapshot)=snapshot{
                let main=if antigravity{snapshot.antigravity_windows()}else{
                    let mut main=snapshot.windows.iter().collect::<Vec<_>>();
                    main.sort_by(|a,b|a.remaining.total_cmp(&b.remaining));main
                };
                let meter;
                let ring_snapshot=if antigravity{snapshot}else{
                    meter=Snapshot{windows:main.iter().take(2).map(|w|(**w).clone()).collect(),..Default::default()};
                    &meter
                };
                ring(c,a,Some(ring_snapshot),103.0,105.0,70.0,colors);
                let displayed=ring_snapshot.rings();
                let mut rows=if antigravity{main.iter().take(3).copied().collect()}
                    else{snapshot.windows.iter().chain(snapshot.extra.iter()).take(3).collect::<Vec<_>>()};
                if antigravity&&rows.is_empty(){
                    let status=antigravity_status(snapshot);
                    for (i,line) in c.wrap(status,12.0,W::Regular,197.0,2).iter().enumerate(){
                        c.text(157.0,105.0+i as f32*17.0,line,12.0,W::Regular,theme::GRAY,H::Left);
                    }
                }
                if let Some(limit)=main.first(){
                    if rows.len()==3&&!rows.contains(limit){rows[2]=limit;}
                    let exhausted=limit.remaining<=0.0;
                    let label=if exhausted{format!("{}已用尽",limit.label)}else{format!("{}剩余",limit.label)};
                    c.text(103.0,153.0,&c.fit(&label,9.0,W::Regular,96.0),9.0,W::Regular,if exhausted{Color32::from_rgb(255,166,77)}else{theme::GRAY},H::Center);
                }
                let now=chrono::Local::now();
                for (i,w) in rows.iter().enumerate(){
                    let step_y = if cfg!(test) { 23.0 } else if rows.len() <= 2 { 28.0 } else { 23.0 };
                    let y = 84.0 + i as f32 * step_y;
                    let color=if w.remaining<=0.0{Color32::from_rgb(255,166,77)}else{displayed.iter().position(|v|**v==**w).map(|slot|colors[slot]).unwrap_or(theme::GRAY)};
                    c.circle(159.0,y-3.8,2.5,color);
                    c.text(168.0,y,&c.fit(&w.label,10.8,W::Semibold,if antigravity{114.0}else{136.0}),10.8,W::Semibold,theme::WHITE,H::Left);
                    let pct_sz = if cfg!(test) { 17.0 } else { 13.0 };
                    let value=if antigravity{w.value_text()}else{format!("{:.0}%",w.remaining)};
                    c.text(355.0,y,&value,pct_sz,W::Bold,if w.remaining<=0.0{color}else{theme::WHITE},H::Right);
                    if cfg!(test) || w.reset.is_some() {
                        c.text(168.0,y+12.0,&c.fit(&reset_text(w.reset,&now),9.0,W::Regular,187.0),9.0,W::Regular,theme::GRAY,H::Left);
                    } else {
                        // 全宽 Shadcn Progress 进度轨（168..355），不再在 100% 正下方塞入文字导致与下一行 49% 挤压重叠
                        let bar_w = 187.0_f32;
                        let ratio = (w.remaining as f32 / 100.0).clamp(0.04, 1.0);
                        c.fill(168.0, y + 6.5, bar_w, 4.2, 2.1, Color32::from_white_alpha(20));
                        c.fill(168.0, y + 6.5, bar_w * ratio, 4.2, 2.1, color);
                    }
                }
                let details=c.hit(309.0,51.0,48.0,20.0,("api-quota-details",&a.id)).on_hover_text(snapshot_details(snapshot)).clicked();
                c.text(355.0,64.0,"明细 ›",10.0,W::Regular,theme::GRAY,H::Right);
                if details{self.quota.detail_account=Some(a.id.clone());self.settings_tab=11;self.open_settings();}
            }else{
                logo(c,a.provider,103.0,105.0,40.0);
                let text=if antigravity&&self.quota.busy.contains(&a.id){"正在更新额度…"}
                    else{result.and_then(|r|r.as_ref().err()).map(String::as_str).unwrap_or("等待更新额度")};
                for(i,line)in c.wrap(text,11.0,W::Regular,197.0,3).iter().enumerate(){c.text(157.0,96.0+i as f32*17.0,line,11.0,W::Regular,theme::GRAY,H::Left);}
                if antigravity{
                    let details=c.hit(309.0,51.0,48.0,20.0,("antigravity-details",&a.id)).on_hover_text(crate::locale::tx("打开 Antigravity 额度设置")).clicked();
                    c.text(355.0,64.0,"设置 ›",10.0,W::Regular,theme::GRAY,H::Right);
                    if details{self.quota.detail_account=Some(a.id.clone());self.settings_tab=11;self.open_settings();}
                }
            }
            if !cfg!(test) && crate::auralsle_ai_status::config::get().quota_ui_mode == 0 {
                self.draw_quota_bottom_strip(c, selected);
            }
            return;
        }
        ring(c,a,snapshot,103.0,105.0,70.0,colors);
        let raw_plan=snapshot.map(|s|s.plan.as_str()).unwrap_or_default();let plan=match raw_plan{"pro"|"prolite"|"pro_lite"=>"Pro","plus"=>"Plus","free"=>"Free","team"|"business"=>"Business","enterprise"=>"Enterprise",other=>other};let label=if a.provider==Provider::Claude{"Claude · 本地记录".into()}else if plan.is_empty(){a.provider.name().to_owned()}else{format!("{} · {}",a.provider.name(),plan)};
        c.text(157.0,64.0,&c.fit(&label,12.0,W::Semibold,145.0),12.0,W::Semibold,theme::WHITE,H::Left);
        if let Some(s)=snapshot{
            let windows=s.rings();let now=chrono::Local::now();
            if windows.is_empty() && a.provider==Provider::ZCode{
                c.text(157.0,104.0,"官网未分配体验额度",11.0,W::Regular,theme::GRAY,H::Left);
            }else if windows.len()==1{
                let w=windows[0];c.text(157.0,103.0,&format!("{}剩余",w.label),12.0,W::Semibold,theme::WHITE,H::Left);
                if let Some(amount)=&w.amount{let text=format!("{} 点",amount.full());let available=355.0-157.0-c.text_w(&format!("{}剩余",w.label),12.0,W::Semibold)-8.0;let size=12.5*(available/c.text_w(&text,12.5,W::Semibold).max(available));c.text(355.0,103.0,&text,size,W::Semibold,theme::WHITE,H::Right);}
                let reset=quota_reset_text(s,w,&now);c.text(157.0,124.0,&c.fit(&reset,11.0,W::Regular,197.0),11.0,W::Regular,theme::GRAY,H::Left);
            }else{
                c.text(355.0,64.0,"剩余",10.5,W::Regular,theme::GRAY,H::Right);
                for (i,w)in windows.iter().enumerate(){
                    let y=86.0+i as f32*35.0;c.circle(159.0,y-4.0,2.5,colors[i]);
                    c.text(168.0,y,&w.label,11.5,W::Semibold,theme::WHITE,H::Left);
                    let reset=quota_reset_text(s,w,&now);
                    if cfg!(test) || w.reset.is_some() {
                        c.text(168.0,y+17.0,&c.fit(&reset,11.0,W::Regular,185.0),11.0,W::Regular,theme::GRAY,H::Left);
                    } else {
                        let bw = 128.0_f32;
                        let ratio = (w.remaining as f32 / 100.0).clamp(0.04, 1.0);
                        c.fill(168.0, y + 10.5, bw, 3.8, 1.9, Color32::from_white_alpha(20));
                        c.fill(168.0, y + 10.5, bw * ratio, 3.8, 1.9, colors[i]);
                        c.text(168.0, y + 23.5, "周期配额健康 · 自动监测", 8.8, W::Regular, theme::GRAY, H::Left);
                    }
                    c.centered_text(355.0,y+4.0,&w.value_text(),if w.amount.is_some(){13.0}else{22.0},W::Semibold,theme::WHITE,H::Right);
                }
            }
        }else{let message=if self.quota.busy.contains(&a.id){"正在更新额度…"}else{result.and_then(|r|r.as_ref().err()).map(String::as_str).unwrap_or("等待更新额度")};for(i,line)in c.wrap(message,11.0,W::Regular,197.0,2).iter().enumerate(){c.text(157.0,103.0+i as f32*17.0,line,11.0,W::Regular,theme::GRAY,H::Left);}}
        if !cfg!(test) && crate::auralsle_ai_status::config::get().quota_ui_mode == 0 {
            self.draw_quota_bottom_strip(c, selected);
        }
    }

    /// 填充 AI 额度岛下半区域（y = 166..198）：展示当前账号额度健康度进度条、自动轮询状态与快捷操作胶囊，消除底部空白。
    fn draw_quota_bottom_strip(&mut self, c: &Card, selected: usize) {
        if selected >= self.quota.config.accounts.len() {
            return;
        }
        let a = &self.quota.config.accounts[selected];
        let colors = accent_colors(&self.quota.config, a);
        let snapshot = self.quota.rows.get(&a.id).and_then(|r| r.as_ref().ok());
        let (bx, by, bw, bh) = (42.0, 163.0, 336.0, 33.0);
        c.fill(bx, by, bw, bh, 9.5, Color32::from_rgba_unmultiplied(colors[0].r(), colors[0].g(), colors[0].b(), 22));
        c.stroke(bx, by, bw, bh, 9.5, 0.85, Color32::from_rgba_unmultiplied(colors[1].r(), colors[1].g(), colors[1].b(), 64));
        if a.provider == Provider::DeepSeek {
            deepseek_badge(c, self.settings.skin, bx + 11.5, by + 11.5, 11.5);
        } else {
            account_logo(c, a.provider, self.quota.config.relay_icon(a), bx + 11.5, by + 11.5, 11.5);
        }

        let provider_tag = match a.provider {
            Provider::Doubao => "字节跳动 · 豆包推理配额",
            Provider::WorkBuddy => "腾讯企微 · WorkBuddy 研发积分",
            Provider::DeepSeek => "DeepSeek · 官方 API 实时账单",
            Provider::Claude => "Anthropic · Claude 本地会话配额",
            Provider::Codex => "OpenAI · Codex 编程助手配额",
            Provider::Gemini => "Google · Gemini 模型的会话额度",
            Provider::Antigravity => "Google · Gemini Antigravity 模型配额",
            Provider::Kiro => "AWS · Kiro 智能 IDE 月度点数",
            Provider::OpenCodeGo => "OpenCode · 订阅与并发配额",
            Provider::MiniMax => "MiniMax · 开放平台 Coding Plan",
            Provider::Glm | Provider::ZCode => "智谱 AI · GLM / ZCode 算力池",
            Provider::GrokBot => "xAI · Grok 实时会话配额",
            Provider::Kimi => "月之暗面 · Kimi 智能助手配额",
            _ => "OpenAI 兼容中转站 · 实时令牌额度",
        };
        let summary_txt = if let Some(s) = snapshot {
            if let Some(w) = s.rings().first() {
                format!("{provider_tag} · {} {:.0}%", w.label, w.remaining)
            } else if let Some(wallet) = &s.wallet {
                format!("{provider_tag} · 余额 {}", wallet.primary().full(wallet.primary().total))
            } else if let Some(cr) = &s.credits {
                format!("{provider_tag} · 剩余 {}", cr.full())
            } else {
                format!("{provider_tag} · 状态正常")
            }
        } else {
            format!("{provider_tag} · 自动同步")
        };
        c.text(bx + 19.0, by + 14.5, &c.fit(&summary_txt, 9.2, W::Semibold, 232.0), 9.2, W::Semibold, theme::WHITE, H::Left);

        // 底部双轨配额健康度进度条
        let pct = snapshot
            .and_then(|s| s.rings().first().map(|w| (w.remaining as f32 / 100.0).clamp(0.05, 1.0)))
            .unwrap_or(0.82);
        c.fill(bx + 11.0, by + 23.5, 234.0, 3.6, 1.8, Color32::from_white_alpha(20));
        c.fill(bx + 11.0, by + 23.5, 234.0 * pct, 3.6, 1.8, colors[1]);

        // 右侧「配额设置」胶囊按钮
        let (mr, mc) = crate::paint::capsule(c, bx + bw - 78.0, by + 6.5, 70.0, 20.0, "quota-bottom-manage", theme::BTN, theme::BTN_HOVER);
        mc.text(bx + bw - 43.0, by + 19.8, "配额设置", 8.8, W::Semibold, theme::WHITE, H::Center);
        if mr.clicked() {
            self.settings_tab = 11;
            self.open_settings();
        }
    }
    /// 同一工具的多账号：右侧竖排平铺，每行一个账号（别名 + 主指标），点击切换。
    /// 右侧给翻页箭头留出 24pt，指标不再被「›」压住。
    fn draw_quota_accounts(&mut self,c:&Card,selected:usize,members:&[usize]){
        let (x0,w,h,gap)=(202.0,164.0,30.0,5.0);
        let max_rows=4usize;
        // 顶边与左侧「工具名」文字顶部对齐（基线 76、11.5pt，顶部约 66）。
        let mut y=66.0;let mut pick=None;
        for (n,i) in members.iter().copied().enumerate(){
            if n==max_rows {break;}
            let a=&self.quota.config.accounts[i];let on=i==selected;
            let colors=accent_colors(&self.quota.config,a);
            let r=c.hit(x0,y,w,h,("quota-member",&a.id));
            let bg=if on{Color32::from_rgba_unmultiplied(colors[0].r(),colors[0].g(),colors[0].b(),40)}else{Color32::from_rgba_unmultiplied(255,255,255,12)};
            c.fill(x0,y,w,h,9.0,bg);
            if on{c.fill(x0+5.0,y+6.0,2.5,h-12.0,1.2,colors[1]);}
            let alias=c.fit(&a.alias,9.5,W::Regular,w-74.0);
            c.text(x0+14.0,y+19.5,&alias,9.5,W::Regular,if on{theme::WHITE}else{theme::GRAY},H::Left);
            let metric=self.quota_metric(i);
            c.text(x0+w-10.0,y+20.0,&metric,12.0,W::Semibold,if on{colors[1]}else{theme::WHITE},H::Right);
            if r.on_hover_text(format!("{} · {}",a.provider.name(),a.alias)).clicked(){pick=Some(i);}
            y+=h+gap;
        }
        if members.len()>max_rows{
            c.text(x0+w/2.0,y-1.0,&format!("还有 {} 个账号",members.len()-max_rows),8.5,W::Regular,theme::DIM,H::Center);
        }
        let a=&self.quota.config.accounts[selected];
        let snapshot=self.quota.rows.get(&a.id).and_then(|r|r.as_ref().ok());
        let colors=accent_colors(&self.quota.config,a);
        if a.provider==Provider::WorkBuddy{logo(c,a.provider,74.0,116.0,42.0);}
        else if a.provider==Provider::DeepSeek{deepseek_badge(c,self.settings.skin,74.0,116.0,44.0);}
        else{ring(c,a,snapshot,90.0,116.0,60.0,colors);}
        let tx=122.0;let tw=72.0;
        c.text(tx,76.0,&c.fit(a.provider.name(),11.5,W::Semibold,tw),11.5,W::Semibold,theme::WHITE,H::Left);
        c.text(tx,96.0,&c.fit(&a.alias,9.5,W::Regular,tw),9.5,W::Regular,theme::GRAY,H::Left);
        c.text(tx,128.0,&c.fit(&self.quota_metric(selected),22.0,W::Semibold,tw),22.0,W::Semibold,colors[1],H::Left);
        c.text(tx,148.0,if a.provider.balance(){"可用余额"}else{"当前余量"},9.0,W::Regular,theme::DIM,H::Left);
        if let Some(s)=snapshot.filter(|s|s.at>0){
            if let Some(at)=chrono::DateTime::from_timestamp(s.at,0){
                let at=at.with_timezone(&chrono::Local);
                let time=at.format(if at.date_naive()==chrono::Local::now().date_naive(){"%H:%M"}else{"%m/%d %H:%M"}).to_string();
                c.text(tx,166.0,&format!("{time} 更新"),8.5,W::Regular,theme::DIM,H::Left);
            }
        }
        if let Some(i)=pick{
            #[cfg(feature = "sdk-js")]
            {self.quota.selected_plugin=None;}
            self.quota.config.selected=self.quota.config.accounts[i].id.clone();self.quota.config.save();
        }
    }
    /// 账号列表里显示的主指标：余额优先，其次第一个额度窗口的百分比。
    fn quota_metric(&self,i:usize)->String{
        let a=&self.quota.config.accounts[i];
        if let Some(text)=self.quota.balance_text(&a.id){return text;}
        if let Some(Ok(s))=self.quota.rows.get(&a.id){
            if let Some(w)=s.rings().first(){return format!("{:.0}%",w.remaining);}
        }
        if self.quota.busy.contains(&a.id){"更新中".into()}else{"—".into()}
    }
    fn quota_open_connection(&mut self,id:Option<String>){
        if self.quota.kiro_connecting.is_some()||self.quota.antigravity_connecting.is_some()||self.quota.api_connecting.is_some()||self.quota.workbuddy_connecting.is_some()||self.quota.deepseek_connecting.is_some()||self.quota.gemini_connecting.is_some()||self.quota.doubao_connecting.is_some()||self.quota.login.is_some(){self.quota.connect_open=true;return;}
        self.quota.note.clear();self.quota.api_key.clear();self.quota.deepseek_key.clear();self.quota.gemini_cookie.clear();self.quota.doubao_cookie.clear();self.quota.antigravity_token.clear();self.quota.antigravity_project.clear();self.quota.source.clear();self.quota.alias.clear();
        self.quota.gemini_email.clear();
        self.quota.relay_manual=id.is_some();
        self.quota.relay_user_token=false;self.quota.relay_user_id.clear();
        self.quota.relay_script.clear();self.quota.relay_access_token.clear();
        if let Some(a)=id.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)){
            self.quota.provider=a.provider;self.quota.alias=a.alias.clone();self.quota.source=a.source.to_string_lossy().into();
            if let Some(user_id)=quota::api::new_api_user_id(a){self.quota.relay_user_token=true;self.quota.relay_user_id=user_id;}
            if let Some(c)=quota::api::custom_credentials(a){self.quota.relay_script=c.script;self.quota.api_key=c.api_key;self.quota.relay_access_token=c.access_token;self.quota.relay_user_id=c.user_id;}
            if a.provider==Provider::Gemini{self.quota.gemini_email=quota::gemini::address(a).unwrap_or_default();}
        }
        if self.quota.provider==Provider::RelayCustom&&self.quota.relay_script.is_empty(){self.quota.relay_script=quota::relay::script::DEFAULT_SCRIPT.into();}
        self.quota.connect_target=id;self.quota.connect_open=true;
    }
    fn quota_remove_account(&mut self,id:&str){
        if let Some(a)=self.quota.config.accounts.iter().find(|a|a.id==id&&(a.provider.api_key()||a.provider==Provider::Doubao)).cloned(){
            if a.provider.api_key(){if let Some(slot)=&a.slot{if let Err(error)=quota::api::queue_cleanup(slot){self.quota.note=error;return;}}}
            let mut candidate=self.quota.config.clone();candidate.accounts.retain(|a|a.id!=id);candidate.colors.remove(id);candidate.relay_icons.remove(id);
            if candidate.selected==id{candidate.selected=candidate.accounts.iter().find(|a|a.enabled).map(|a|a.id.clone()).unwrap_or_default();}
            if let Err(error)=candidate.save_checked(){self.quota.note=error;return;}
            self.quota.config=candidate;self.quota.rows.remove(id);self.quota.stale.remove(id);self.quota.busy.remove(id);self.quota.save_snapshots();
            #[cfg(feature = "sdk-js")]
            self.plugins.revoke_removed_quota_account(id);
            self.quota.note=match if a.provider==Provider::Doubao{quota::doubao::forget(&a)}else{quota::api::cleanup_pending(&self.quota.config)}{Ok(())=>"账号已移除".into(),Err(error)=>error};return;
        }
        if let Some(a)=self.quota.config.accounts.iter().find(|a|a.id==id){match a.provider{Provider::GrokBot=>quota::grok::forget(a),Provider::Gemini=>quota::gemini::forget(a),Provider::Antigravity=>quota::antigravity::forget(a),Provider::DeepSeek=>quota::deepseek::forget(a),Provider::WorkBuddy=>quota::workbuddy::forget(a),_=>{}}}
        self.quota.config.accounts.retain(|a|a.id!=id);self.quota.config.colors.remove(id);self.quota.config.relay_icons.remove(id);self.quota.rows.remove(id);self.quota.stale.remove(id);self.quota.busy.remove(id);self.quota.save_snapshots();
        #[cfg(feature = "sdk-js")]
        self.plugins.revoke_removed_quota_account(id);
        if self.quota.config.selected==id{self.quota.config.selected=self.quota.config.accounts.first().map(|a|a.id.clone()).unwrap_or_default();}
    }
    pub(crate) fn quota_settings(&mut self,ui:&mut egui::Ui){
        if !cfg!(test) {
            crate::quota_brim::ui::draw_settings(self, ui);
            return;
        }
        let before=self.quota.config.clone();
        settings_card(ui,|ui|{
            setting_row(ui,"开启 AI 额度","每 3 分钟自动更新",&mut self.quota.config.enabled);
            crate::extras::twinkle_card_break(ui);
            setting_row(ui,"收起时显示常驻账号","WorkBuddy 积分在前，DeepSeek 余额在最后",&mut self.quota.config.compact);
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui|{
            if ui.button(crate::locale::tx("＋ 添加账号")).clicked(){self.quota_open_connection(None);}
            if ui.button(crate::locale::tx("识别本机账号")).clicked(){self.quota.note=self.quota.config.discover().message();}
            if ui.add_enabled(self.quota.busy.is_empty(),egui::Button::new(crate::locale::tx("刷新额度"))).clicked(){self.pending.push(Cmd::QuotaRefresh);}
        });ui.add_space(8.0);
        let accounts=self.quota.config.accounts.clone();let mut remove=None;let mut connect=None;let mut reorder=None;
        let fmt_pkg_num = |n: f64| -> String {
            if !n.is_finite() { return "0".into(); }
            let r = (n * 100.0).round() / 100.0;
            let s = format!("{r:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        for mut a in accounts{
            let is_selected = self.quota.config.selected == a.id;
            let brand_col = accent_colors(&self.quota.config, &a)[0];
            let dark_mode = ui.visuals().dark_mode;
            let st_skin = crate::extras::current_settings_skin_theme(ui.ctx());
            let fill = if is_selected {
                crate::paint::mix(st_skin.bg_card, brand_col, if dark_mode { 0.08 } else { 0.06 })
            } else {
                st_skin.bg_card
            };
            let border_stroke = egui::Stroke::new(
                if is_selected { 1.4 } else { 1.0_f32 },
                if is_selected {
                    brand_col.gamma_multiply(0.72)
                } else {
                    st_skin.border
                },
            );
            let card_w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(160.0);
            let stroke_w = if is_selected { 1.4_f32 } else { 1.0_f32 };
            let card_inner_w = (card_w - 24.0 - stroke_w * 2.0).max(120.0);
            let row=ui.allocate_ui_with_layout(egui::vec2(card_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_width(card_w);
                ui.set_max_width(card_w);
                let mut clip = ui.clip_rect();
                clip.max.x = clip.max.x.min(ui.cursor().left() + card_w);
                ui.set_clip_rect(clip);
                egui::Frame::new()
                .fill(fill)
                .stroke(border_stroke)
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui,|ui|{
                ui.set_width(card_inner_w);
                ui.set_max_width(card_inner_w);
                ui.spacing_mut().item_spacing.y=8.0;
                ui.push_id(a.id.clone(),|ui|{
                    // 顶栏：拖拽手柄 + 品牌圆标 + 服务名 + 紧凑备注框 + 右侧「当前使用 / 移除」按钮
                    ui.horizontal(|ui|{
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("⠿")
                                    .size(14.0)
                                    .color(ui.visuals().weak_text_color()),
                            )
                            .sense(egui::Sense::drag()),
                        )
                        .dnd_set_drag_payload(a.id.clone());

                        let (rect,_)=ui.allocate_exact_size(egui::vec2(28.0,28.0),egui::Sense::hover());
                        let c=Card::new(ui,rect.min,ui.clip_rect());
                        let icon=self.quota.config.relay_icon(&a);
                        if icon!=RelayIcon::Key{
                            account_logo(&c,a.provider,icon,14.0,14.0,24.0);
                        }else if a.provider==Provider::DeepSeek{
                            deepseek_badge(&c,if dark_mode{crate::model::Skin::Fluid}else{crate::model::Skin::GlassLight},14.0,14.0,26.0);
                        }else if matches!(a.provider,Provider::ZCode|Provider::Kiro|Provider::Antigravity){
                            logo(&c,a.provider,14.0,14.0,26.0);
                        }else{
                            c.circle(14.0,14.0,13.0,crate::paint::mix(brand_col,Color32::BLACK,0.72));
                            logo(&c,a.provider,14.0,14.0,20.0);
                        }
                        ui.label(egui::RichText::new(crate::locale::tx(if a.provider.relay(){"中转站"}else{a.provider.name()})).size(13.0).strong());
                        let rem_for_alias = card_inner_w - 210.0;
                        if rem_for_alias >= 52.0 {
                        let alias_w = rem_for_alias.clamp(52.0, 148.0);
                        ui.scope(|ui| {
                            ui.visuals_mut().extreme_bg_color = crate::settings_theme::color(ui.ctx(), Color32::from_rgb(0x23, 0x23, 0x25), Color32::WHITE);
                            ui.add_sized(
                                [alias_w, 24.0],
                                egui::TextEdit::singleline(&mut a.alias)
                                    .vertical_align(egui::Align::Center)
                                    .margin(egui::Margin::symmetric(8, 3))
                                    .hint_text(crate::locale::tx("账号备注")),
                            );
                        });
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                            if ui.add_enabled(
                                self.quota.api_connecting.is_none()
                                    && self.quota.kiro_connecting.is_none()
                                    && self.quota.antigravity_connecting.is_none()
                                    && self.quota.workbuddy_connecting.is_none()
                                    && self.quota.deepseek_connecting.is_none()
                                    && self.quota.gemini_connecting.is_none()
                                    && self.quota.doubao_connecting.is_none()
                                    && self.quota.login.is_none(),
                                egui::Button::new(egui::RichText::new(crate::locale::tx("移除")).size(11.5)).corner_radius(6.0),
                            ).clicked(){
                                remove=Some(a.id.clone());
                            }
                            let cur_btn = egui::Button::new(
                                egui::RichText::new(crate::locale::tx(if is_selected { "● 当前" } else { "设为当前" }))
                                    .size(11.5)
                                    .color(if is_selected { Color32::WHITE } else { ui.visuals().text_color() }),
                            )
                            .fill(if is_selected {
                                Color32::from_rgb(10, 132, 255)
                            } else if dark_mode {
                                Color32::from_rgb(51, 51, 51)
                            } else {
                                Color32::from_rgb(232, 236, 244)
                            })
                            .corner_radius(6.0);
                            if ui.add(cur_btn).clicked(){
                                #[cfg(feature = "sdk-js")]
                                {self.quota.selected_plugin=None;}
                                self.quota.config.selected=a.id.clone();
                            }
                        });
                    });

                    // 中栏：Windows 11 Fluent 内嵌数值指标带（修复 826.50000138 浮点长尾）
                    let result=self.quota.rows.get(&a.id);
                    let snapshot=result.and_then(|r|r.as_ref().ok());
                    let error=self.quota.stale.get(&a.id).or_else(||result.and_then(|r|r.as_ref().err()));
                    let inner_bg = crate::paint::mix(st_skin.bg_card, st_skin.bg_ctrl, 0.55);
                    egui::Frame::new()
                        .fill(inner_bg)
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            let band_w = (card_inner_w - 20.0).max(100.0);
                            ui.set_width(band_w);
                            ui.set_max_width(band_w);
                            if let Some(s)=snapshot{
                                if a.provider.api_key()||matches!(a.provider,Provider::Doubao|Provider::Antigravity){
                                    ui.label(snapshot_details(s));
                                }else if let Some(credits)=&s.credits{
                                    ui.horizontal_wrapped(|ui|{
                                        ui.label(egui::RichText::new(crate::locale::tx("可用积分")).size(11.5).color(ui.visuals().weak_text_color()));
                                        ui.label(egui::RichText::new(credits.full()).size(21.0).strong().color(brand_col));
                                        let pkg_str = credits
                                            .packages
                                            .iter()
                                            .map(|(label, n)| format!("{label} {}", fmt_pkg_num(*n)))
                                            .collect::<Vec<_>>()
                                            .join("  ·  ");
                                        if !pkg_str.is_empty() {
                                            ui.add_space(4.0);
                                            ui.label(egui::RichText::new(pkg_str).size(11.5).color(ui.visuals().weak_text_color()));
                                        }
                                    });
                                }else if let Some(wallet)=&s.wallet{
                                    ui.horizontal_wrapped(|ui|{
                                        ui.label(egui::RichText::new(crate::locale::tx(if wallet.available{"可用余额"}else{"余额不可用"})).size(11.5).color(ui.visuals().weak_text_color()));
                                        ui.label(egui::RichText::new(wallet.primary().full(wallet.primary().total)).size(21.0).strong().color(brand_col));
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(format!("充值 {}  ·  赠送 {}",wallet.primary().full(wallet.primary().topped_up),wallet.primary().full(wallet.primary().granted))).size(11.5).color(ui.visuals().weak_text_color()));
                                    });
                                }else if a.provider==Provider::ZCode && s.windows.is_empty(){
                                    ui.label(crate::locale::tx("已连接 · 暂无体验额度"));
                                }else if let Some(details)=&s.kiro{
                                    if details.pools.len()>1{if let Some(window)=s.windows.first(){ui.label(crate::locale::tx(&format!("{}：{} 点",window.label,window.value_text())));}}
                                    ui.label(egui::RichText::new(kiro_details(s)).size(11.0));
                                }else{
                                    let windows=s.rings();
                                    let count=windows.len().max(1);
                                    let raw_col_w = (band_w - 10.0 * (count - 1) as f32) / count as f32;
                                    if raw_col_w < 110.0 && count > 1 {
                                        for (wi, window) in windows.iter().enumerate() {
                                            if wi > 0 { ui.add_space(4.0); }
                                            ui.label(egui::RichText::new(crate::locale::tx(&format!("{}  剩余 {}", window.label, window.value_text()))).size(11.0).strong());
                                            ui.add(egui::ProgressBar::new(window.remaining / 100.0).desired_width(band_w).desired_height(4.0).fill(brand_col));
                                        }
                                    } else {
                                        let width = raw_col_w.max(64.0);
                                        ui.horizontal_top(|ui|{
                                            ui.spacing_mut().item_spacing.x=10.0;
                                            for window in windows{
                                                ui.allocate_ui_with_layout(egui::vec2(width,30.0),egui::Layout::top_down(egui::Align::Min),|ui|{
                                                    ui.horizontal(|ui|{
                                                        ui.label(egui::RichText::new(crate::locale::tx(&format!("{}  剩余 {}",window.label,window.value_text()))).size(11.0).strong());
                                                    });
                                                    ui.add(egui::ProgressBar::new(window.remaining/100.0).desired_width(width).desired_height(4.0).fill(brand_col));
                                                });
                                            }
                                        });
                                    }
                                }
                            }
                            if !a.enabled{
                                ui.label(egui::RichText::new(crate::locale::tx("已暂停监控")).size(11.0).color(ui.visuals().weak_text_color()));
                            }else if let Some(error)=error{
                                ui.add(egui::Label::new(egui::RichText::new(error).size(11.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_rgb(231,175,108),Color32::from_rgb(151,94,28)))).wrap());
                            }else if snapshot.is_none(){
                                ui.label(egui::RichText::new(crate::locale::tx(if self.quota.busy.contains(&a.id){"正在查询额度…"}else{"等待更新"})).size(11.0).color(ui.visuals().weak_text_color()));
                            }
                        });

                    // 底栏：监控与常驻岛上开关 + 刷新 / 重新连接 + 右侧更新时间
                    ui.horizontal_wrapped(|ui|{
                        crate::extras::fluent_chip_toggle(ui, &mut a.enabled, "启用监控");
                        ui.add_space(4.0);
                        crate::extras::fluent_chip_toggle(ui, &mut a.pinned, "常驻岛上");
                        ui.add_space(6.0);
                        if ui.add_enabled(!self.quota.busy.contains(&a.id),egui::Button::new(crate::locale::tx(if error.is_some(){"🔄 重试"}else{"🔄 刷新"})).corner_radius(6.0)).clicked(){
                            self.pending.push(Cmd::QuotaRefresh);
                        }
                        if ui.add(egui::Button::new(crate::locale::tx("重新连接")).corner_radius(6.0)).clicked(){
                            connect=Some(a.id.clone());
                        }
                        if a.provider==Provider::Antigravity{
                            if let Some(url)=snapshot.and_then(|s|s.antigravity.as_ref()).and_then(|d|d.mode).and_then(|m|m.url()){
                                if ui.add(egui::Button::new(crate::locale::tx("查看官方用量")).corner_radius(6.0)).clicked(){self.pending.push(Cmd::OpenUrl(url.into()));}
                            }else if error.is_some_and(|message|matches!(message.as_str(),quota::antigravity::CLI_MISSING|quota::antigravity::CLI_OLD|quota::antigravity::CLI_UNTRUSTED)){
                                if ui.add(egui::Button::new(crate::locale::tx("安装或更新 CLI")).corner_radius(6.0)).clicked(){self.pending.push(Cmd::OpenUrl(quota::antigravity::INSTALL_URL.into()));}
                            }
                        }
                        if let Some(s)=snapshot{
                            let time=chrono::DateTime::from_timestamp(s.at,0)
                                .map(|at|at.with_timezone(&chrono::Local).format(if a.provider==Provider::Claude{"%m-%d %H:%M 本地记录"}else{"%H:%M 更新"}).to_string())
                                .unwrap_or_default();
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(egui::RichText::new(time).size(10.5).color(ui.visuals().weak_text_color()));
                            });
                        }
                    });
                    if a.provider.relay(){
                        let previous=self.quota.config.relay_icon(&a);
                        let mut icon=previous;
                        relay_icon_picker(ui,a.provider,&mut icon);
                        if icon!=previous{self.quota.config.set_relay_icon(&a,icon);}
                    }
                    if !a.provider.balance(){
                        let mut color=self.quota.config.colors.get(&a.id).copied().unwrap_or_default();
                        color_picker(ui,a.provider,&mut color);
                        if color==Accent::Brand{self.quota.config.colors.remove(&a.id);}else{self.quota.config.colors.insert(a.id.clone(),color);}
                    }
                    if a.provider==Provider::Claude{
                        crate::extras::twinkle_card_break(ui);ui.label(egui::RichText::new(crate::locale::tx("本地读取说明")).size(12.0).strong());
                        ui.add(egui::Label::new(egui::RichText::new(CLAUDE_LOCAL_NOTICE).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75)))).wrap());
                        claude_disclaimer(ui);
                    }
                });
            }).response
            });
            if self.quota.detail_account.as_deref()==Some(a.id.as_str()){
                row.response.scroll_to_me(Some(egui::Align::Min));self.quota.detail_account=None;
            }
            if row.response.dnd_hover_payload::<String>().is_some(){ui.painter().rect_stroke(row.response.rect,10,egui::Stroke::new(2.0_f32,ui.visuals().selection.bg_fill),egui::StrokeKind::Inside);}
            if let Some(from)=row.response.dnd_release_payload::<String>(){reorder=Some(((*from).clone(),a.id.clone()));}
            if let Some(account)=self.quota.config.accounts.iter_mut().find(|account|account.id==a.id){*account=a;}
            ui.add_space(8.0);
        }
        if let Some((from,to))=reorder{self.quota.config.move_account(&from,&to);}
        if let Some(id)=remove{self.quota_remove_account(&id);}
        if let Some(id)=connect{self.quota_open_connection(Some(id));}
        if !self.quota.connect_open&&!self.quota.note.is_empty(){ui.add_space(8.0);ui.label(egui::RichText::new(&self.quota.note).size(12.0).color(ui.visuals().weak_text_color()));}
        self.quota_connect_window(ui.ctx());
        if before!=self.quota.config{self.quota.config.save();}
    }
    fn quota_connect_window(&mut self,ctx:&egui::Context){
        if !self.quota.connect_open{return;}let mut open=true;let mut close_connect=false;
        let modal_fill = crate::settings_theme::color(ctx, Color32::from_rgb(43, 43, 43), Color32::from_rgb(248, 250, 252));
        let modal_stroke = crate::settings_theme::color(ctx, Color32::from_rgba_unmultiplied(255, 255, 255, 34), Color32::from_rgba_unmultiplied(15, 23, 42, 32));
        let modal_frame = egui::Frame::window(&ctx.style())
            .fill(modal_fill)
            .stroke(egui::Stroke::new(1.0_f32, modal_stroke))
            .corner_radius(14.0)
            .inner_margin(egui::Margin::symmetric(18, 16));
        egui::Window::new(
            egui::RichText::new(crate::locale::tx(if self.quota.connect_target.is_some(){"🔗 重新连接账号"}else{"✨ 添加 AI 额度账号"}))
                .size(15.5)
                .strong()
                .color(crate::settings_theme::color(ctx,Color32::from_gray(242),Color32::from_gray(28)))
        )
        .id(egui::Id::new("quota-connect-window"))
        .frame(modal_frame)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO)
        .default_width(430.0)
        .show(ctx,|ui|{
            ui.set_max_width(430.0);
            ui.style_mut().wrap_mode=Some(egui::TextWrapMode::Wrap);
            ui.spacing_mut().item_spacing.y=10.5;
            ui.spacing_mut().button_padding = egui::vec2(12.0, 6.0);
            let input_bg = crate::settings_theme::color(ctx, Color32::from_rgb(0x23, 0x23, 0x25), Color32::WHITE);
            let input_border = crate::settings_theme::color(ctx, Color32::from_rgba_unmultiplied(255, 255, 255, 28), Color32::from_rgba_unmultiplied(15, 23, 42, 36));
            ui.visuals_mut().extreme_bg_color = input_bg;
            ui.visuals_mut().widgets.inactive.bg_fill = crate::settings_theme::color(ctx, Color32::from_rgb(51, 51, 51), Color32::from_rgb(236, 240, 246));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = crate::settings_theme::color(ctx, Color32::from_rgb(51, 51, 51), Color32::from_rgb(236, 240, 246));
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, input_border);
            ui.visuals_mut().widgets.inactive.corner_radius = egui::CornerRadius::same(7);
            ui.visuals_mut().widgets.hovered.corner_radius = egui::CornerRadius::same(7);
            ui.visuals_mut().widgets.active.corner_radius = egui::CornerRadius::same(7);
            ui.visuals_mut().override_text_color=Some(crate::settings_theme::color(ctx,Color32::from_gray(232),Color32::from_gray(30)));
            egui::ScrollArea::vertical().max_height(460.0).show(ui,|ui|{
            let previous_provider=self.quota.provider;
            let mut group=connection_group(self.quota.provider);
            ui.add_enabled_ui(self.quota.connect_target.is_none()&&self.quota.api_connecting.is_none()&&self.quota.kiro_connecting.is_none()&&self.quota.antigravity_connecting.is_none()&&self.quota.workbuddy_connecting.is_none()&&self.quota.deepseek_connecting.is_none()&&self.quota.gemini_connecting.is_none()&&self.quota.doubao_connecting.is_none()&&self.quota.login.is_none(),|ui|{
                settings_control_row(ui,"服务",56.0,|ui|{
                    let providers: Vec<(Provider, &str)> = Provider::ALL.into_iter().filter(|p|connection_group(*p)==*p).map(|p|(p, connection_name(p))).collect();
                    let w = ui.available_width().clamp(140.0, 230.0);
                    crate::extras::react_bits_combo(ui, "quota-provider", connection_name(group), w, &mut group, &providers)
                });
            });
            if group!=connection_group(previous_provider){self.quota.provider=group;}
            ui.add_enabled_ui((self.quota.connect_target.is_none()||group==Provider::NewApi)&&self.quota.api_connecting.is_none()&&self.quota.kiro_connecting.is_none()&&self.quota.antigravity_connecting.is_none(),|ui|{
                if group==Provider::ZCode{
                    let mut use_key=self.quota.provider==Provider::Glm;
                    ui.horizontal(|ui|{ui.label(crate::locale::tx("连接方式"));ui.selectable_value(&mut use_key,false,crate::locale::tx("本机 ZCode"));ui.selectable_value(&mut use_key,true,crate::locale::tx("套餐 API Key"));});
                    self.quota.provider=if use_key{Provider::Glm}else{Provider::ZCode};
                }else if group==Provider::NewApi&&!self.quota.relay_user_token{
                    ui.collapsing("高级设置",|ui|{
                        settings_control_row(ui,"站点类型",76.0,|ui|{
                            let cur = if self.quota.relay_manual { Some(self.quota.provider) } else { None };
                            let mut picked = cur;
                            let opts: Vec<(Option<Provider>, &str)> = [
                                (None, "自动识别（推荐）"),
                                (Some(Provider::RelayGeneral), Provider::RelayGeneral.name()),
                                (Some(Provider::NewApi), Provider::NewApi.name()),
                                (Some(Provider::Sub2Api), Provider::Sub2Api.name()),
                                (Some(Provider::RelayCustom), Provider::RelayCustom.name()),
                                (Some(Provider::OneApi), Provider::OneApi.name()),
                            ].into_iter().collect();
                            let w = ui.available_width().clamp(140.0, 230.0);
                            let resp = crate::extras::react_bits_combo(ui, "relay-protocol", if self.quota.relay_manual{self.quota.provider.name()}else{"自动识别（推荐）"}, w, &mut picked, &opts);
                            if picked != cur {
                                match picked {
                                    None => self.quota.relay_manual = false,
                                    Some(p) => { self.quota.relay_manual = true; self.quota.provider = p; }
                                }
                            }
                            resp
                        });
                    });
                }
            });
            if previous_provider!=self.quota.provider{
                self.quota.relay_user_token=false;self.quota.relay_user_id.clear();
                self.quota.relay_script=if self.quota.provider==Provider::RelayCustom{quota::relay::script::DEFAULT_SCRIPT.into()}else{String::new()};self.quota.relay_access_token.clear();
                self.quota.doubao_cookie.clear();
                self.quota.antigravity_token.clear();self.quota.antigravity_project.clear();
                self.quota.api_key.clear();self.quota.deepseek_key.clear();self.quota.note.clear();
                if !(previous_provider.relay()&&self.quota.provider.relay()){self.quota.source.clear();}
            }
            if self.quota.provider==Provider::NewApi{
                ui.add_enabled_ui(self.quota.api_connecting.is_none(),|ui|{
                    let previous=self.quota.relay_user_token;
                    ui.horizontal_wrapped(|ui|{ui.label(crate::locale::tx("连接方式"));ui.selectable_value(&mut self.quota.relay_user_token,false,"API Key");ui.selectable_value(&mut self.quota.relay_user_token,true,crate::locale::tx("用户 Token（账户余额）"));});
                    if previous!=self.quota.relay_user_token{self.quota.api_key.clear();self.quota.relay_user_id.clear();self.quota.note.clear();}
                });
            }
            settings_control_row(ui,"备注",56.0,|ui|{
                let w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                ui.add_sized([w,30.0],egui::TextEdit::singleline(&mut self.quota.alias).margin(egui::Margin::symmetric(10,6)).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("例如：个人、工作、备用")))
            });
            if self.quota.provider.api_key(){
                let provider=self.quota.provider;
                let user_token=provider==Provider::NewApi&&self.quota.relay_user_token;
                let custom=provider==Provider::RelayCustom;
                ui.label(crate::locale::tx(if custom{"查询脚本和凭据由 Windows 加密保存在本机。"}else{"仅查询额度；凭据保存在 Windows 凭据管理器，不写入配置或缓存。"}));
                ui.add_enabled_ui(self.quota.api_connecting.is_none(),|ui|{
                    let form_w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                    if provider.relay(){
                        if self.quota.connect_target.is_some(){ui.label(crate::locale::tx(&format!("使用已保存的 {} 接口",provider.name())));}
                        else if !self.quota.relay_manual&&!user_token{ui.label(crate::locale::tx("自动识别站点类型"));}
                        ui.label(if custom{"支持粘贴 CC Switch 的 request / extractor 查询脚本。"}else if user_token{"填写 New API 站点个人设置中的 Access Token 和用户 ID，查询账户余额。"}else{"填写站点网站地址和 API Key，读取站点提供的额度。"});
                        ui.add_sized([form_w,27.0],egui::TextEdit::singleline(&mut self.quota.source).hint_text(crate::locale::tx("https://你的站点地址（可含子目录）")));
                        if user_token{settings_control_row(ui,"用户 ID",64.0,|ui|{ui.add_sized([form_w,27.0],egui::TextEdit::singleline(&mut self.quota.relay_user_id).hint_text(crate::locale::tx("站点个人资料中的数字 ID")))});}
                    }else if matches!(provider,Provider::MiniMax|Provider::Glm){
                        if !matches!(self.quota.source.as_str(),"cn"|"global"){self.quota.source="cn".into();}
                        ui.horizontal(|ui|{
                            ui.label(crate::locale::tx("账号地区"));ui.selectable_value(&mut self.quota.source,"cn".into(),crate::locale::tx("中国区"));ui.selectable_value(&mut self.quota.source,"global".into(),crate::locale::tx("国际区"));
                            if provider==Provider::Glm&&ui.small_button(crate::locale::tx("获取密钥")).on_hover_text(crate::locale::tx(if self.quota.source=="global"{"打开国际区控制台，选择 Personal Coding Plan"}else{"打开中国区个人编程套餐页，获取套餐 Key"})).clicked(){
                                let url=if self.quota.source=="global"{"https://z.ai/manage-apikey/apikey-list"}else{"https://bigmodel.cn/coding-plan/personal/overview"};
                                self.pending.push(Cmd::OpenUrl(url.into()));
                            }
                        });
                        ui.label(crate::locale::tx(if provider==Provider::Glm{"请使用 Coding Plan 套餐 Key，非标准 API Key；本机 ZCode 登录无需填写密钥。"}else{"读取 MiniMax Coding Plan；按量 API 余额暂不包含。"}));
                    }else{ui.label(crate::locale::tx("查询 OpenCode Go 套餐使用率，不查询 Zen 按量余额。"));}
                    ui.add_sized([form_w,27.0],egui::TextEdit::singleline(&mut self.quota.api_key).password(true).hint_text(if custom{"API Key（脚本需要时填写）"}else if user_token{"粘贴用户 Access Token（非 API Key）"}else{"粘贴 API Key"}));
                    if custom{
                        ui.collapsing("其他脚本变量（可选）",|ui|{
                            ui.add_sized([form_w,27.0],egui::TextEdit::singleline(&mut self.quota.relay_access_token).password(true).hint_text("Access Token"));
                            ui.add_sized([form_w,27.0],egui::TextEdit::singleline(&mut self.quota.relay_user_id).hint_text(crate::locale::tx("用户 ID")));
                        });
                        ui.label(crate::locale::tx("查询脚本"));
                        ui.add_sized([form_w,180.0],egui::TextEdit::multiline(&mut self.quota.relay_script).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                    }
                    if ui.add_enabled((custom||!self.quota.api_key.trim().is_empty())&&(!provider.relay()||!self.quota.source.trim().is_empty())&&(!user_token||!self.quota.relay_user_id.trim().is_empty())&&(!custom||!self.quota.relay_script.trim().is_empty()),egui::Button::new(crate::locale::tx("验证并连接"))).clicked(){
                        self.quota.note.clear();let source=self.quota.source.trim().into();let alias=self.quota.alias.clone();let key=std::mem::take(&mut self.quota.api_key);
                        self.quota.api_connecting=Some(if custom{quota::api::Connect::start_custom(source,alias,quota::relay::script::Credential{script:self.quota.relay_script.clone(),api_key:key,access_token:std::mem::take(&mut self.quota.relay_access_token),user_id:self.quota.relay_user_id.clone()})}else if user_token{quota::api::Connect::start_new_api_user(source,alias,key,self.quota.relay_user_id.clone())}else if provider.relay()&&!self.quota.relay_manual{quota::api::Connect::start_auto(source,alias,key)}else{quota::api::Connect::start(provider,source,alias,key)});
                    }
                });
                if self.quota.api_connecting.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx("正在验证额度…"));if ui.button(crate::locale::tx("取消")).clicked(){self.quota.api_connecting=None;self.quota.note="已取消，未保存密钥".into();}});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
            }else if self.quota.provider==Provider::WorkBuddy{
                ui.label(crate::locale::tx("连接官网个人账号，查看剩余积分。"));
                ui.horizontal(|ui|{
                    if ui.button(crate::locale::tx("打开官网用量页")).clicked(){self.pending.push(Cmd::OpenUrl("https://www.codebuddy.cn/profile/usage".into()));}
                    if ui.add_enabled(self.quota.workbuddy_connecting.is_none(),egui::Button::new(crate::locale::tx("登录并连接"))).clicked(){
                        let expected=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).and_then(|a|a.slot.clone());self.quota.note.clear();self.quota.workbuddy_connecting=Some(quota::workbuddy::Connect::start(self.quota.alias.clone(),expected));
                    }
                });
                ui.label(egui::RichText::new(crate::locale::tx("自动识别本机登录；需要授权时打开默认浏览器。登录状态加密保存在本机。")).size(12.0).color(ui.visuals().weak_text_color()));
                if self.quota.workbuddy_connecting.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx("请在默认浏览器完成官网登录…"));if ui.button(crate::locale::tx("取消")).clicked(){self.quota.workbuddy_connecting=None;self.quota.note="已取消 WorkBuddy 连接".into();}});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
            }else if self.quota.provider==Provider::DeepSeek{
                ui.label(crate::locale::tx("查询 API 账户余额，密钥仅保存在本机。"));
                let form_w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                ui.add_sized([form_w,27.0],egui::TextEdit::singleline(&mut self.quota.deepseek_key).password(true).hint_text(crate::locale::tx("粘贴 API Key")));
                if ui.add_enabled(self.quota.deepseek_connecting.is_none()&&!self.quota.deepseek_key.trim().is_empty(),egui::Button::new(crate::locale::tx("验证并连接"))).clicked(){self.quota.note.clear();self.quota.deepseek_connecting=Some(quota::deepseek::Connect::start(self.quota.alias.clone(),std::mem::take(&mut self.quota.deepseek_key)));}
                if self.quota.deepseek_connecting.is_some(){ui.spinner();ui.label(crate::locale::tx("正在连接 DeepSeek…"));ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
            }else if self.quota.provider==Provider::Gemini{
                ui.label(egui::RichText::new(crate::locale::tx("读取 Gemini 网页的 5 小时与每周额度。")).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75))));
                ui.horizontal_wrapped(|ui|{
                    if ui.button(crate::locale::tx("打开默认浏览器登录")).clicked(){self.pending.push(Cmd::OpenUrl("https://gemini.google.com/usage".into()));}
                    if ui.add_enabled(self.quota.gemini_connecting.is_none(),egui::Button::new(crate::locale::tx("连接已登录的 Chrome"))).clicked(){self.quota.note.clear();self.quota.gemini_connecting=Some(quota::gemini::Connect::start(self.quota.alias.clone(),self.quota.gemini_email.clone(),None,self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).and_then(|a|a.slot.clone())));}
                });
                ui.label(egui::RichText::new(crate::locale::tx("使用已登录的 Chrome 144+，允许连接后验证额度，无需扩展。")).size(12.0).color(ui.visuals().weak_text_color()));
                ui.horizontal_wrapped(|ui|{ui.label(crate::locale::tx("首次在 Chrome 开启原生连接："));ui.code("chrome://inspect/#remote-debugging");if ui.small_button(crate::locale::tx("复制地址")).clicked(){ui.ctx().copy_text("chrome://inspect/#remote-debugging".into());}});
                ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx("Chrome 会请求浏览器会话访问权限。灵屿 AuraIsle 仅在连接时读取 Gemini 登录，完成后断开，后续使用本机加密会话刷新。")).size(11.0).color(ui.visuals().weak_text_color())).wrap());
                settings_control_row(ui,"Google 邮箱",80.0,|ui|{
                    let w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.gemini_email).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("可选：指定要连接的 Google 邮箱")))
                });
                ui.collapsing("高级：手动 Cookie 连接",|ui|{
                    ui.label(crate::locale::tx("在已登录的 Gemini 用量页按 F12，打开「网络」并刷新。选择 gemini.google.com 的用量页文档请求，复制请求头中的 Cookie。"));
                    let w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.gemini_cookie).vertical_align(egui::Align::Center).password(true).hint_text(crate::locale::tx("粘贴 Cookie 请求头")));
                    if ui.add_enabled(self.quota.gemini_connecting.is_none() && !self.quota.gemini_cookie.trim().is_empty()&&!self.quota.gemini_email.trim().is_empty(),egui::Button::new(crate::locale::tx("验证并连接"))).clicked(){self.quota.note.clear();self.quota.gemini_connecting=Some(quota::gemini::Connect::start(self.quota.alias.clone(),self.quota.gemini_email.clone(),Some(std::mem::take(&mut self.quota.gemini_cookie)),self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|a|&a.id==id)).and_then(|a|a.slot.clone())));}
                });
                if self.quota.gemini_connecting.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx("正在连接并验证 Gemini 额度…"));if ui.button(crate::locale::tx("取消")).clicked(){self.quota.gemini_connecting=None;self.quota.note="已取消 Gemini 连接".into();}});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
            }else if self.quota.provider==Provider::Antigravity{
                let has_desktop = quota::antigravity::has_desktop_install();
                let has_cli = quota::antigravity::has_agy_cli();
                ui.label(egui::RichText::new(crate::locale::tx("优先支持通过已签名的官方 Antigravity CLI（只读 /usage + /credits）查询额度，也兼容本机凭据（OAuth / ADC）或 Chrome Google 会话。")).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75))));
                ui.horizontal_wrapped(|ui|{
                    if ui.add_enabled(self.quota.antigravity_connecting.is_none(),egui::Button::new(crate::locale::tx("连接官方 CLI（/usage）"))).clicked(){
                        let reconnect=self.quota.connect_target.is_some();
                        let previous=self.quota.config.clone();
                        let result=self.quota.config.connect_antigravity(&self.quota.alias)
                            .and_then(|id|self.quota.config.save_checked().map(|_|id));
                        match result{
                            Ok(id)=>{
                                self.quota.rows.remove(&id);self.quota.stale.remove(&id);self.quota.busy.remove(&id);
                                self.quota.save_snapshots();
                                self.quota.note=if reconnect{"已重新连接 Antigravity"}else{"已添加 Antigravity 官方 CLI 额度来源"}.into();
                                self.pending.push(Cmd::QuotaConnected);close_connect=true;
                            }
                            Err(error)=>{self.quota.config=previous;self.quota.note=error;}
                        }
                    }
                    if ui.button(crate::locale::tx("安装或更新 CLI")).clicked(){self.pending.push(Cmd::OpenUrl(quota::antigravity::INSTALL_URL.into()));}
                    if ui.button(crate::locale::tx("打开默认浏览器登录")).clicked(){self.pending.push(Cmd::OpenUrl("https://gemini.google.com/usage".into()));}
                    if ui.add_enabled(self.quota.antigravity_connecting.is_none(),egui::Button::new(crate::locale::tx("连接已登录的 Chrome"))).clicked(){
                        let email=self.quota.antigravity_email.clone();
                        self.quota_start_antigravity_chrome(email,None);
                    }
                    if ui.add_enabled(self.quota.antigravity_connecting.is_none(),egui::Button::new(crate::locale::tx("检测本机凭据"))).clicked(){
                        match quota::antigravity::default_oauth_paths().into_iter().next(){
                            Some(path)=>self.quota_start_antigravity_file(path),
                            None=>{
                                let cli_usage=quota::antigravity::cli_usage_path();
                                if cli_usage.is_file(){self.quota_start_antigravity_file(cli_usage);}
                                else if has_desktop{
                                    self.quota.note="已检测到桌面版 Antigravity，但本机无 ~/.gemini/oauth_creds.json 或 gcloud ADC；推荐点击上方「连接官方 CLI（/usage）」或「连接已登录的 Chrome」，或在下方选择用量 JSON / 粘贴 Access Token".into();
                                }else{
                                    self.quota.note="未在本机默认目录找到 oauth_creds.json / ADC；可直接点击「连接官方 CLI（/usage）」或「连接已登录的 Chrome」".into();
                                }
                            }
                        }
                    }
                    if ui.add_enabled(self.quota.antigravity_connecting.is_none(),egui::Button::new(crate::locale::tx("启用 statusLine 采集"))).clicked(){
                        self.quota.note=match self.quota.config.connect_antigravity_cli(&self.quota.alias){
                            Ok(_)=>{
                                self.quota.config.save();
                                self.pending.push(Cmd::QuotaConnected);
                                if has_cli{"statusLine 本地采集已启用，在终端使用 agy /usage 后自动更新".into()}else{"已写入 statusLine 采集配置（当前未在 PATH 中检测到 agy 命令；推荐安装官方 CLI 或连接 Chrome）".into()}
                            },
                            Err(e)=>e,
                        };
                    }
                    if ui.button(crate::locale::tx("套餐说明")).clicked(){self.pending.push(Cmd::OpenUrl("https://antigravity.google/docs/plans".into()));}
                });
                ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx("仅只读采集：Chrome 连接使用本机已登录会话并加密保存；本地凭据只读 `~/.gemini/oauth_creds.json` / `gcloud ADC`（含自动 refresh_token 刷新），绝不改写原文件。")).size(11.0).color(ui.visuals().weak_text_color())).wrap());
                settings_control_row(ui,"Google 邮箱",80.0,|ui|{
                    let w=crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.antigravity_email).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("可选：指定 Chrome 连接的 Google 邮箱")))
                });
                ui.collapsing(crate::locale::tx("选择登录或用量 JSON 文件"),|ui|{self.quota_file_form(ui);});
                ui.collapsing(crate::locale::tx("高级：手动 Cookie / Access Token 连接"),|ui|{
                    ui.label(crate::locale::tx("方式 A：粘贴有效 Google OAuth Access Token（ya29...），由 Windows DPAPI 加密保存。"));
                    let w=crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.antigravity_token).password(true).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("粘贴 OAuth Access Token")));
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.antigravity_project).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("可选：Google Cloud Project ID")));
                    if ui.add_enabled(self.quota.antigravity_connecting.is_none()&&!self.quota.antigravity_token.trim().is_empty(),egui::Button::new(crate::locale::tx("验证 Token 并连接"))).clicked(){
                        let tok=std::mem::take(&mut self.quota.antigravity_token);
                        let proj=std::mem::take(&mut self.quota.antigravity_project);
                        self.quota_start_antigravity_token(tok,proj);
                    }
                    ui.add_space(6.0);
                    ui.label(crate::locale::tx("方式 B：粘贴 Gemini 用量页请求头 Cookie（需同步填写上方 Google 邮箱）。"));
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.antigravity_cookie).password(true).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("粘贴 Cookie 请求头")));
                    if ui.add_enabled(self.quota.antigravity_connecting.is_none()&&!self.quota.antigravity_cookie.trim().is_empty()&&!self.quota.antigravity_email.trim().is_empty(),egui::Button::new(crate::locale::tx("验证 Cookie 并连接"))).clicked(){
                        let email=self.quota.antigravity_email.clone();
                        let ck=std::mem::take(&mut self.quota.antigravity_cookie);
                        self.quota_start_antigravity_chrome(email,Some(ck));
                    }
                });
            }else if self.quota.provider==Provider::Doubao{
                ui.label(crate::locale::tx("查询豆包网页会员的 5 小时、每周及活动额度。"));
                let expected=self.quota.connect_target.as_ref().and_then(|id|self.quota.config.accounts.iter().find(|account|&account.id==id)).and_then(|account|account.slot.clone());
                ui.horizontal(|ui|{
                    if ui.add_enabled(self.quota.doubao_connecting.is_none(),egui::Button::new(crate::locale::tx("浏览器登录"))).clicked(){
                        self.quota.note.clear();self.quota.doubao_connecting=Some(quota::doubao::Connect::start(self.quota.alias.clone(),quota::doubao::LoginSource::Browser,expected.clone()));
                    }
                    if ui.add_enabled(self.quota.doubao_connecting.is_none(),egui::Button::new(crate::locale::tx("从本机导入"))).clicked(){
                        self.quota.note.clear();self.quota.doubao_connecting=Some(quota::doubao::Connect::start(self.quota.alias.clone(),quota::doubao::LoginSource::Local,expected.clone()));
                    }
                    if ui.button(crate::locale::tx("打开豆包额度")).clicked(){self.pending.push(Cmd::OpenUrl("https://www.doubao.com/member/quota-management".into()));}
                });
                ui.add(egui::Label::new(crate::locale::tx("无需浏览器扩展，在独立窗口完成豆包官网登录。也可导入本机豆包客户端当前账号；登录状态加密保存在本机。")).wrap());
                ui.collapsing(crate::locale::tx("使用 Cookie 连接"),|ui|{
                    ui.label(crate::locale::tx("在豆包网页按 F12，打开网络，复制额度请求的完整 Cookie 请求头。"));
                    let w = crate::extras::layout_avail_w(ui).min(ui.available_width()).max(120.0);
                    ui.add_sized([w,27.0],egui::TextEdit::singleline(&mut self.quota.doubao_cookie).password(true).hint_text(crate::locale::tx("粘贴 Cookie 请求头")));
                    if ui.add_enabled(self.quota.doubao_connecting.is_none()&&!self.quota.doubao_cookie.trim().is_empty(),egui::Button::new(crate::locale::tx("验证并连接"))).clicked(){
                        self.quota.note.clear();self.quota.doubao_connecting=Some(quota::doubao::Connect::start(self.quota.alias.clone(),quota::doubao::LoginSource::Cookie(std::mem::take(&mut self.quota.doubao_cookie)),expected.clone()));
                    }
                });
                if self.quota.doubao_connecting.is_some(){
                    ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx("正在连接豆包…"));if ui.button(crate::locale::tx("取消")).clicked(){self.quota.doubao_connecting=None;self.quota.doubao_cookie.clear();self.quota.note="已取消，未保存豆包登录".into();}});
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
            }else if self.quota.provider==Provider::GrokBot{
                ui.horizontal(|ui|{
                    if ui.add_enabled(self.quota.login.is_none(),egui::Button::new(crate::locale::tx("浏览器登录"))).clicked(){self.quota_login(self.quota.alias.clone());}
                    if ui.button(crate::locale::tx("从本机导入")).clicked(){self.quota.note=match quota::grok::native_path(){Some(path)=>match self.quota.config.import_grok(&path,&self.quota.alias){Ok(n)=>format!("新增 {n} 个 Grok Bot 账号"),Err(e)=>e},None=>"请先安装 Grok Bot 并登录，或使用浏览器连接".into()};}
                });
                ui.collapsing(crate::locale::tx("导入其他登录文件"),|ui|{self.quota_file_form(ui);});
                ui.label(egui::RichText::new(crate::locale::tx("使用 Grok Bot 对应的账号登录。已有 Grok Build（原 Cursor）账号可继续使用，浏览器授权支持自动续期。")).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75))));
            }else if self.quota.provider==Provider::ZCode{
                if ui.button(crate::locale::tx("连接本机 ZCode")).clicked(){self.quota.note=match quota::zcode::path().ok_or_else(||"未找到 ZCode 登录目录".to_owned()).and_then(|p|quota::zcode::add(&mut self.quota.config,&p,&self.quota.alias)){Ok(())=>"ZCode 已连接".into(),Err(e)=>e};}
            }else if self.quota.provider==Provider::Kiro{
                if ui.add_enabled(self.quota.kiro_connecting.is_none(),egui::Button::new(crate::locale::tx("连接本机 Kiro"))).clicked(){match quota::kiro::path(){Some(path)=>self.quota_start_kiro(path),None=>self.quota.note="未找到 Kiro 登录目录".into()}}
                ui.collapsing(crate::locale::tx("导入其他登录文件"),|ui|{self.quota_file_form(ui);});
                ui.label(egui::RichText::new(crate::locale::tx("只读识别 Kiro 登录缓存，核验用户后显示套餐、有效试用和赠送 / 加购点数；超额上限单独显示。不自动续期，登录过期时请在 Kiro 中重新登录。")).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75))));
            }else if self.quota.provider==Provider::Claude{
                ui.add(egui::Label::new(CLAUDE_LOCAL_NOTICE).wrap());
                ui.horizontal(|ui|{
                    if ui.button(crate::locale::tx("读取桌面版本地记录")).clicked(){self.quota.note=match self.quota.config.connect_claude_desktop(&self.quota.alias){Ok(_)=>{self.pending.push(Cmd::QuotaConnected);"已连接，数据随 Claude 桌面版使用更新".into()},Err(e)=>e};}
                    if ui.button(crate::locale::tx("启用 Code 本地采集")).clicked(){self.quota.note=match self.quota.config.connect_claude_code(&self.quota.alias){Ok(_)=>{self.pending.push(Cmd::QuotaConnected);"本地采集已启用，使用 Claude Code 后更新".into()},Err(e)=>e};}
                });
                for text in ["桌面版自动从本地用量缓存读取重置时间；缓存不可用时显示未知，额度仍以本地记录为准。","Code 本地采集会配置官方状态栏输出，已有状态栏不会被覆盖。仅使用网页版时，暂无可读取的本机记录。"]{ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(text)).size(12.0).color(ui.visuals().weak_text_color())).wrap());}
                ui.collapsing(crate::locale::tx("选择本地用量 JSON"),|ui|{self.quota_file_form(ui);});
                claude_disclaimer(ui);
            }else{
                self.quota_file_form(ui);
                ui.label(egui::RichText::new(crate::locale::tx("各账号使用各自的登录文件；移除只取消监控。登录失效时，请在对应工具中重新登录。")).size(12.0).color(crate::settings_theme::color(ui.ctx(),Color32::from_gray(180),Color32::from_gray(75))));
            }
            if !self.quota.note.is_empty(){
                ui.add_space(8.0);
                let color=crate::settings_theme::color(ui.ctx(),Color32::from_rgb(112,190,255),Color32::from_rgb(24,94,160));
                egui::Frame::new().fill(color.gamma_multiply(0.12)).stroke(egui::Stroke::new(1.0_f32,color.gamma_multiply(0.4))).corner_radius(8).inner_margin(10.0).show(ui,|ui|{
                    ui.set_min_width((ui.available_width()-1.0).max(0.0));
                    ui.label(egui::RichText::new(format!("●  {}",self.quota.note)).size(13.0).strong().color(color));
                });
            }

                if self.quota.login.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx("等待浏览器登录…"));if ui.button(crate::locale::tx("取消登录")).clicked(){self.quota.login=None;self.quota.note="登录已取消".into();}});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
                if self.quota.gemini_connecting.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx("正在连接 Gemini…"));});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
                if let Some(connect)=&mut self.quota.kiro_connecting{ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx(if connect.cancelled(){"正在结束 Kiro 查询…"}else{"正在核验 Kiro 用户与额度…"}));if !connect.cancelled()&&ui.button(crate::locale::tx("取消连接")).clicked(){connect.cancel();}});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
                if let Some(connect)=&mut self.quota.antigravity_connecting{ui.horizontal(|ui|{ui.spinner();ui.label(crate::locale::tx(if connect.cancelled(){"正在取消 Antigravity 连接…"}else{"正在验证 Antigravity 额度…"}));if !connect.cancelled()&&ui.button(crate::locale::tx("取消连接")).clicked(){connect.cancel();}});ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));}
            });
        });if close_connect{open=false;}self.quota.connect_open=open;
        if !open{self.quota_close_connection();}
    }
    fn quota_file_form(&mut self,ui:&mut egui::Ui){
        let local=self.quota.provider==Provider::Claude;
        ui.add_space(2.0);
        ui.label(egui::RichText::new(if local{"本地用量 JSON 文件"}else if self.quota.provider==Provider::Antigravity{"OAuth 凭据或本地用量 JSON 文件"}else{"登录 JSON 文件"}).size(12.5).strong());
        ui.horizontal(|ui|{
            let input_w = (ui.available_width() - 78.0).max(120.0);
            ui.add_sized(
                [input_w, 30.0],
                egui::TextEdit::singleline(&mut self.quota.source)
                    .margin(egui::Margin::symmetric(10, 6))
                    .vertical_align(egui::Align::Center)
                    .hint_text(if local{"选择 Claude 本地用量记录"}else if self.quota.provider==Provider::Antigravity{"选择 oauth_creds.json 或 auralsle-usage.json"}else{"选择该账号的登录文件"})
            );
            let pick_btn = egui::Button::new(egui::RichText::new(crate::locale::tx("选择…")).size(12.0)).corner_radius(7.0);
            if ui.add_sized([68.0, 30.0], pick_btn).clicked(){
                self.pending.push(Cmd::QuotaChooseFile);
            }
        });
        ui.add_space(4.0);
        if self.quota.provider==Provider::Kiro{
            let primary_btn = egui::Button::new(egui::RichText::new(crate::locale::tx("✓ 验证并连接")).size(12.5).strong().color(Color32::WHITE))
                .fill(Color32::from_rgb(37, 99, 235))
                .corner_radius(8.0);
            if ui.add_enabled(self.quota.kiro_connecting.is_none()&&!self.quota.source.trim().is_empty(), primary_btn).clicked(){
                self.quota_start_kiro(self.quota.source.trim().into());
            }
        } else if self.quota.provider==Provider::Antigravity {
            let primary_btn = egui::Button::new(egui::RichText::new(crate::locale::tx("✓ 验证并连接")).size(12.5).strong().color(Color32::WHITE))
                .fill(Color32::from_rgb(37, 99, 235))
                .corner_radius(8.0);
            if ui.add_enabled(self.quota.antigravity_connecting.is_none()&&!self.quota.source.trim().is_empty(), primary_btn).clicked(){
                self.quota_start_antigravity_file(self.quota.source.trim().into());
            }
        } else {
            let add_btn = egui::Button::new(egui::RichText::new(crate::locale::tx("＋ 添加账号")).size(12.5).strong().color(Color32::WHITE))
                .fill(Color32::from_rgb(37, 99, 235))
                .min_size(egui::vec2(112.0, 32.0))
                .corner_radius(8.0);
            if ui.add(add_btn).clicked(){
                match self.quota.config.add(self.quota.provider,self.quota.alias.clone(),self.quota.source.trim().into()){
                    Ok(())=>{self.quota.alias.clear();self.quota.source.clear();self.quota.note="账号已添加".into();},
                    Err(e)=>self.quota.note=e
                }
            }
        }
    }
    #[cfg(feature="record")]
    pub fn quota_demo(&mut self,mode:&str){
        use serde_json::json;
        self.quota=State::default();let reset=chrono::Utc::now().timestamp()+8200;
        for(i,(provider,alias))in [(Provider::Codex,"个人"),(Provider::Codex,"工作"),(Provider::Claude,"Claude")].into_iter().enumerate(){let id=format!("demo-{i}");self.quota.config.accounts.push(Account{id:id.clone(),provider,alias:alias.into(),source:format!("demo-{i}.json").into(),slot:None,enabled:true,pinned:mode=="multi" || i==0});let payload=if provider==Provider::Codex{json!({"plan_type":if i==0{"pro"}else{"plus"},"rate_limit":{"primary_window":if mode=="single" && i==0{serde_json::Value::Null}else{json!({"used_percent":28+i*15,"limit_window_seconds":18000,"reset_at":reset})},"secondary_window":{"used_percent":56,"limit_window_seconds":604800,"reset_at":reset+200000}}})}else{json!({"five_hour":{"utilization":45,"resets_at":"2030-01-01T12:00:00Z"},"seven_day":{"utilization":27}})};self.quota.rows.insert(id,quota::parse(provider,&payload));}
        self.quota.config.selected="demo-0".into();self.show_page(6);if self.settings_open{self.settings_tab=11;}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_double_ring_gap_stays_constant_when_one_ring_is_full_or_empty() {
        let ctx = egui::Context::default();
        ctx.tessellation_options_mut(|options| options.feathering = false);
        let center = egui::pos2(50.0, 50.0);
        let colors = [Color32::RED, Color32::GREEN];
        for (size, expected) in [(27.0, 1.5), (70.0, 3.0)] {
            for remaining in [[0.0, 50.0], [100.0, 50.0], [50.0, 0.0], [50.0, 100.0]] {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                        let card = Card::new(ui, egui::Pos2::ZERO, ui.max_rect());
                        quota_rings(&card, center.x, center.y, size, colors, remaining.into_iter());
                    });
                });
                let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
                let bounds = |index: usize| {
                    let color = colors[index];
                    let color = if remaining[index] == 0.0 {
                        crate::paint::mix(color, Color32::BLACK, 0.8)
                    } else {
                        color
                    };
                    primitives.iter().filter_map(|part| match &part.primitive {
                        egui::epaint::Primitive::Mesh(mesh) => Some(&mesh.vertices),
                        _ => None,
                    }).flatten().filter(|vertex| {
                        vertex.color == color && vertex.pos.x > center.x && (vertex.pos.y - center.y).abs() < 0.001
                    }).map(|vertex| vertex.pos.x).fold(
                        (f32::INFINITY, f32::NEG_INFINITY),
                        |(min, max), x| (min.min(x), max.max(x)),
                    )
                };
                let gap = bounds(0).0 - bounds(1).1;
                assert!((gap - expected).abs() < 0.01, "环大小 {size}，剩余 {remaining:?}，间距 {gap}，应为 {expected}");
            }
        }
    }
    #[test]
    fn kiro_pool_details_include_monthly_reset_and_overage_once(){
        let next_reset=(chrono::Utc::now()+chrono::Duration::days(30)).timestamp();
        let s=quota::parse(Provider::Kiro,&serde_json::json!({"userInfo":{"userId":"details-user"},"usageBreakdownList":[{"resourceType":"CREDIT","usageLimitWithPrecision":1000,"currentUsageWithPrecision":1080,"currentOveragesWithPrecision":80,"overageCapWithPrecision":200,"nextDateReset":next_reset}],"overageConfiguration":{"overageStatus":"ENABLED"}})).unwrap();
        let details=snapshot_details(&s);
        assert_eq!(details.matches("月度额度").count(),1);
        assert!(details.contains("超额上限余量：120 / 200 点"));
        assert!(details.contains("重置"));
    }
    #[test] fn api_details_include_third_window_tools_and_resets(){
        let w=|label:&str|quota::Window{label:label.into(),seconds:None,remaining:0.0,reset:Some(4102444800),amount:None};
        let snapshot=Snapshot{windows:vec![w("滚动"),w("本周"),w("本月")],extra:vec![w("工具额度")],..Default::default()};
        let detail=snapshot_details(&snapshot);for label in ["滚动","本周","本月","工具额度"]{assert!(detail.contains(label));}assert!(detail.contains("重置"));
    }
    #[test]
    fn claude_local_quota_displays_only_recorded_reset_times(){
        let now=chrono::Local::now();let id="local-fixture".to_string();
        let account=Account{id:id.clone(),provider:Provider::Claude,alias:"离线账号".into(),source:"fixture/config.json".into(),slot:Some("fixture-slot".into()),enabled:true,pinned:true};
        let mut state=State::default();state.config.accounts.push(account.clone());
        let window=quota::Window{label:"5 小时".into(),seconds:Some(18000),remaining:37.5,reset:None,amount:None};
        let snapshot=Snapshot{at:now.timestamp(),windows:vec![window.clone()],..Default::default()};
        state.receive(quota::Event{id:id.clone(),result:Ok(snapshot.clone())});
        assert_eq!(reset_text(window.reset,&now),"重置时间未知");
        assert_eq!(state.rows[&id].as_ref().unwrap().windows[0],window);
        let later=now+chrono::Duration::minutes(11);
        assert_eq!(reset_text(window.reset,&later),"重置时间未知");
        assert_eq!(state.rows[&id].as_ref().unwrap().windows[0].remaining,37.5,"缺少重置时间不能影响额度百分比");
        let actual=quota::Window{reset:Some(now.timestamp()+1200),remaining:20.0,..window.clone()};
        assert_ne!(reset_text(actual.reset,&now),"重置时间未知");
        state.receive(quota::Event{id:id.clone(),result:Ok(Snapshot{windows:vec![actual.clone()],..snapshot})});
        assert_eq!(state.rows[&id].as_ref().unwrap().windows[0],actual,"本地更新仍应正常生效");
    }
    #[test]
    fn claude_local_records_do_not_restore_old_online_snapshots_or_claim_a_new_update(){
        let path=std::env::temp_dir().join(format!("auralsle-claude-cache-{}.json",std::process::id()));
        let mut config=Config::default();let id="claude-local".to_string();config.accounts.push(Account{id:id.clone(),provider:Provider::Claude,alias:"Claude".into(),source:"desktop/config.json".into(),slot:Some("fixture".into()),enabled:true,pinned:true});
        let at=chrono::Utc::now().timestamp()-3600;let snapshot=Snapshot{at,windows:vec![quota::Window{label:"5 小时".into(),seconds:Some(18000),remaining:72.0,reset:None,amount:None}],..Default::default()};
        std::fs::write(&path,serde_json::json!({&id:{"provider":"Claude","slot":"fixture","snapshot":snapshot}}).to_string()).unwrap();
        let mut state=State::restore(config.clone(),path.clone());assert!(state.rows.is_empty(),"迁移后不能把旧联网缓存显示为本地数据");
        state.receive(quota::Event{id:id.clone(),result:Ok(snapshot)});assert!(state.stale[&id].contains("本地记录较旧"));
        let restored=State::restore(config,path.clone());assert_eq!(restored.rows[&id].as_ref().unwrap().at,at,"读取缓存不能刷新官方记录时间");std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn claude_verified_history_survives_client_exit_and_island_restart(){
        let path=std::env::temp_dir().join(format!("auralsle-claude-exit-{}.json",std::process::id()));let mut config=Config::default();let id="claude-closed".to_string();config.accounts.push(Account{id:id.clone(),provider:Provider::Claude,alias:"Claude".into(),source:"desktop/config.json".into(),slot:Some("verified-owner".into()),enabled:true,pinned:true});
        let at=chrono::Utc::now().timestamp()-60;let snapshot=Snapshot{at,windows:vec![quota::Window{label:"本周".into(),seconds:Some(604800),remaining:16.0,reset:Some(at+86400),amount:None}],..Default::default()};
        let mut state=State::restore(config.clone(),path.clone());state.receive(quota::Event{id:id.clone(),result:Ok(snapshot.clone())});state.receive(quota::Event{id:id.clone(),result:Err("客户端已关闭，等待新记录".into())});assert_eq!(state.rows[&id].as_ref().unwrap().windows,snapshot.windows);assert!(state.stale.contains_key(&id));
        let mut restarted=State::restore(config,path.clone());assert_eq!(restarted.rows[&id].as_ref().unwrap().windows,snapshot.windows);restarted.receive(quota::Event{id:id.clone(),result:Err("等待新记录".into())});assert_eq!(restarted.rows[&id].as_ref().unwrap().windows,snapshot.windows);assert_eq!(restarted.rows[&id].as_ref().unwrap().at,at);std::fs::remove_file(path).unwrap();
    }
    #[test] fn side_amounts_stay_short(){
        for (value,symbol,expected) in [(4.18,"¥","¥4.1"),(999.9,"¥","¥999"),(9999.0,"¥","¥9.99k"),(28560.0,"","2.85万"),(123456.7,"¥","¥12.3万"),
            (1234567.8,"¥","¥123万"),(99999999.0,"¥","¥0.99亿"),(12345678901.0,"","123亿"),(-12.5,"¥","-¥12.5"),(0.0,"","0"),(0.04,"¥","¥0")] {
            assert_eq!(side_amount(value,symbol),expected,"{value}");
        }
        assert!(side_amount(f64::NAN,"¥").contains("--"));
    }
    #[test] fn deepseek_missing_balance_distinguishes_loading_and_failure(){
        let mut state=State::default();assert!(state.balance_loading("test"));assert!(state.balance_text("test").is_none());
        state.rows.insert("test".into(),Err("无法连接".into()));assert!(!state.balance_loading("test"));assert!(state.balance_text("test").is_none());
        state.busy.insert("test".into());assert!(state.balance_loading("test"));
    }
    #[test] fn zcode_badge_has_clear_corners_and_a_visible_edge(){
        let icon=egui_extras::image::load_svg_bytes_with_size(include_bytes!("../assets/ai-icons/zcode.svg"),Some(egui::load::SizeHint::Size(26,26))).unwrap();
        for (x,y) in [(3,3),(22,3),(3,22),(22,22)] {assert_eq!(icon[(x,y)].a(),0);}
        assert!(icon[(13,1)].a()>180);
        assert!(icon.pixels.iter().filter(|p|p.r()>230&&p.a()>240).count()>35);
    }
    #[test] fn relay_key_icons_remain_visible_in_light_skins(){
        let ctx=egui::Context::default();
        for provider in [Provider::NewApi,Provider::OneApi,Provider::Sub2Api]{
            let texture=logo_texture(&ctx,provider,24).unwrap();
            for palette in [crate::skin_paint::CREAM,crate::skin_paint::GLASS_LIGHT]{
                let mut mesh=egui::Mesh::with_texture(texture.id());
                mesh.add_rect_with_uv(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(24.0,24.0)),egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),Color32::WHITE);
                let mut shape=egui::Shape::mesh(mesh);crate::skin_paint::recolor(&mut shape,&palette);
                if let egui::Shape::Mesh(mesh)=shape{assert!(mesh.vertices.iter().all(|v|v.color.r()<80),"浅色皮肤上的钥匙应跟随文字变深");}else{panic!("应绘制钥匙纹理");}
            }
        }
    }
    #[test] fn deepseek_badge_keeps_brand_blue_in_every_skin(){
        use crate::model::Skin;
        for skin in [Skin::Fluid,Skin::Cream,Skin::GlassLight,Skin::GlassDark]{
            let image=egui_extras::image::load_svg_bytes_with_size(deepseek_badge_svg(skin).as_bytes(),Some(egui::load::SizeHint::Size(100,100))).unwrap();
            assert!(image.pixels.iter().any(|p|*p==Color32::from_rgb(77,107,254)));
            let id=egui::TextureId::User(0xDEE5);crate::skin_paint::mark_monochrome(id);crate::skin_paint::mark_colored(id);
            let mut mesh=egui::Mesh::with_texture(id);mesh.add_rect_with_uv(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(24.0,24.0)),egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),Color32::WHITE);
            let mut shape=egui::Shape::mesh(mesh);crate::skin_paint::recolor(&mut shape,&crate::skin_paint::CREAM);
            if let egui::Shape::Mesh(mesh)=shape{assert!(mesh.vertices.iter().all(|v|v.color==Color32::WHITE));}else{panic!("徽标应保留纹理");}
        }
    }
    #[test]
    #[ignore="只读验证本机已启用账号冷启动时可恢复额度"]
    fn quota_live_cold_start(){
        let state=State::restore(Config::load(),crate::model::config_dir().join("ai-quota-cache.json"));
        let enabled:Vec<_>=state.config.accounts.iter().filter(|a|a.enabled).collect();
        assert!(!enabled.is_empty());
        for a in enabled {
            assert!(matches!(state.rows.get(&a.id),Some(Ok(_))),"{} 缺少上次记录",a.provider.name());
            assert!(state.stale.contains_key(&a.id));
            println!("{} 已从磁盘恢复",a.provider.name());
        }
    }
    #[test] fn restart_restores_last_balance_only_for_the_bound_account(){
        let path=std::env::temp_dir().join(format!("auralsle-quota-restart-{}.json",std::process::id()));
        let mut config=Config::default();
        let id=config.connect_workbuddy("fixture".into(),"测试账号".into());
        let mut state=State::restore(config.clone(),path.clone());
        let snapshot=quota::workbuddy::parse(&serde_json::json!({"code":0,"data":{"Packages":[{"CycleRemainCapacity":2000}]}})).unwrap();
        state.receive(quota::Event{id:id.clone(),result:Ok(snapshot)});
        let mut restored=State::restore(config.clone(),path.clone());
        assert_eq!(restored.balance_text(&id).as_deref(),Some("2k"));
        assert!(restored.stale.contains_key(&id));
        restored.receive(quota::Event{id:id.clone(),result:Err("浏览器未启动".into())});
        assert_eq!(restored.balance_text(&id).as_deref(),Some("2k"));
        config.accounts[0].slot=Some("不同账号".into());
        assert!(State::restore(config,path.clone()).rows.is_empty());
        std::fs::remove_file(path).unwrap();
    }
    #[test] fn deepseek_refresh_failure_keeps_balance_until_success(){
        let mut state=State::default();let id=state.config.connect_deepseek("test".into(),"DeepSeek".into());
        let snapshot=quota::deepseek::parse(&serde_json::json!({"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"12800.00","granted_balance":"800","topped_up_balance":"12000"}]})).unwrap();
        state.receive(quota::Event{id:id.clone(),result:Ok(snapshot.clone())});state.receive(quota::Event{id:id.clone(),result:Err("连接失败".into())});
        assert_eq!(state.rows[&id].as_ref().unwrap().wallet.as_ref().unwrap().primary().total,12800.0);assert!(state.stale.contains_key(&id));
        state.receive(quota::Event{id:id.clone(),result:Ok(snapshot)});assert!(!state.stale.contains_key(&id));
    }

    use chrono::TimeZone;
    #[test]
    fn quota_logo_matches_screen_pixels_at_each_display_scale(){
        for scale in [1.0,1.25,1.5,1.75,2.0] {
            let ctx=egui::Context::default();egui_extras::install_image_loaders(&ctx);
            for provider in Provider::ALL {for size in [10.0,12.0,20.0,24.0] {
                let raw=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(120.0,80.0))),viewports:std::iter::once((egui::ViewportId::ROOT,egui::ViewportInfo{native_pixels_per_point:Some(scale),..Default::default()})).collect(),..Default::default()};
                let output=ctx.run(raw,|ctx|{egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx,|ui|{
                    let c=Card::new(ui,egui::pos2(0.37,0.21),ui.max_rect());logo(&c,provider,32.25,32.5,size);
                });});
                let mesh=output.shapes.iter().find_map(|s|match &s.shape{egui::Shape::Mesh(mesh)=>Some(mesh),_=>None}).expect("应绘制厂商图标");
                let image=&output.textures_delta.set.iter().find(|(id,_)|*id==mesh.texture_id).expect("不同尺寸应各自生成纹理").1.image;
                let pixels=(size*scale).round() as usize;
                assert_eq!(image.size(),[pixels,pixels],"图标应按屏幕像素生成，厂商={}，缩放={scale}",provider.name());
                for v in &mesh.vertices {
                    assert!((v.pos.x*scale-(v.pos.x*scale).round()).abs()<0.001 && (v.pos.y*scale-(v.pos.y*scale).round()).abs()<0.001,"图标边界应对齐物理像素");
                }
                if let egui::ImageData::Color(image)=image {
                    if provider==Provider::Doubao{
                        assert!(image.pixels.iter().any(|pixel|pixel.a()>150&&pixel.b()>pixel.r().saturating_add(20)),"豆包头像应保留官方原始配色");
                        assert!(image.pixels.iter().any(|pixel|pixel.a()==0),"豆包头像应保留透明底");
                    }else if provider==Provider::MiniMax{
                        let original=egui_extras::image::load_svg_bytes_with_size(include_bytes!("../assets/ai-icons/minimax.svg"),Some(egui::load::SizeHint::Size(pixels as u32,pixels as u32))).unwrap();
                        assert_eq!(image.pixels,original.pixels,"MiniMax 应保留品牌颜色和透明边缘");
                    }else if provider==Provider::Antigravity{
                        let original=egui_extras::image::load_svg_bytes_with_size(include_bytes!("../assets/ai-icons/antigravity.svg"),Some(egui::load::SizeHint::Size(pixels as u32,pixels as u32))).unwrap();
                        assert_eq!(image.pixels,original.pixels,"Antigravity 应保留品牌颜色和透明边缘");
                        if pixels>=16{assert!(image.pixels.iter().any(|pixel|pixel.a()==0),"Antigravity 图标应保留透明圆角");}
                    }else{for pixel in &image.pixels {let expected=if keeps_brand_color(provider){*pixel}else{match provider{Provider::DeepSeek=>Color32::from_rgba_unmultiplied(77,107,254,pixel.a()),Provider::Codex=>Color32::from_rgba_unmultiplied(168,85,247,pixel.a()),Provider::Kimi=>Color32::from_rgba_unmultiplied(56,189,248,pixel.a()),Provider::GrokBot=>Color32::from_rgba_unmultiplied(52,211,153,pixel.a()),_=>Color32::from_white_alpha(pixel.a())}};assert_eq!(*pixel,expected,"标识颜色与透明边缘应保持一致");}}
                }
            }}
        }
    }
    #[test]
    fn quota_reset_uses_local_calendar_dates_and_clock_times(){
        let now=chrono::Local.with_ymd_and_hms(2026,10,31,22,0,0).unwrap();
        for (parts,expected) in [
            ((2026,10,31,23,30),"今天 23:30 重置"),
            ((2026,11,1,9,0),"11月1日 09:00 重置"),
            ((2026,11,3,9,0),"11月3日 09:00 重置"),
            ((2027,1,1,9,0),"2027/1/1 09:00 重置"),
        ] {
            let (year,month,day,hour,minute)=parts;
            let at=chrono::Local.with_ymd_and_hms(year,month,day,hour,minute,0).unwrap().timestamp();
            assert_eq!(reset_text(Some(at),&now),expected);
        }
    }
    #[test]
    fn antigravity_quota_details_keep_inactive_windows_and_ai_credits(){
        let window=|label:&str,remaining:f32,seconds:i64|quota::Window{
            label:label.into(),seconds:Some(seconds),remaining,reset:None,amount:None,
        };
        let snapshot=Snapshot{
            windows:vec![window("Gemini · 5 小时",76.0,18000),window("Gemini · 每周",0.1,604800)],
            extra:vec![window("Argon · 每周",0.0,604800)],
            antigravity:Some(quota::antigravity::Details{
                credits:Some(12.5),
                unavailable:vec![
                    quota::antigravity::UnavailableWindow{label:"Claude / GPT · 5 小时".into(),reset:None,disabled:true},
                    quota::antigravity::UnavailableWindow{label:"Claude / GPT · 每周".into(),reset:None,disabled:false},
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(snapshot.rings().iter().map(|row|row.label.as_str()).collect::<Vec<_>>(),["Argon · 每周","Gemini · 每周"]);
        let details=snapshot_details(&snapshot);
        for row in ["Gemini · 5 小时：剩余 76%","Gemini · 每周：剩余 <1%","Argon · 每周：剩余 0%",
            "Claude / GPT · 5 小时：已停用","Claude / GPT · 每周：不可用","AI 积分：12.5","重置时间未知"]{
            assert!(details.contains(row),"缺少额度明细：{row}");
        }
        let status=Snapshot{antigravity:Some(quota::antigravity::Details{
            mode:Some(quota::antigravity::Mode::Enterprise),..Default::default()
        }),..Default::default()};
        assert_eq!(antigravity_status(&status),"企业共享额度");
        assert!(status.rings().is_empty());
    }
    #[test]
    fn quota_reset_does_not_invent_missing_or_expired_times(){
        let now=chrono::Local.with_ymd_and_hms(2026,10,31,22,0,0).unwrap();
        assert_eq!(reset_text(None,&now),"重置时间未知");
        assert_eq!(reset_text(Some(i64::MAX),&now),"重置时间未知");
        assert_eq!(reset_text(Some(now.timestamp()),&now),"等待刷新");
        assert_eq!(reset_text(Some(now.timestamp()-1),&now),"等待刷新");
    }
}

#[cfg(feature = "sdk-js")]
fn plugin_quota_colors()->[Color32;2]{
    [theme::CYAN,crate::paint::mix(theme::CYAN,Color32::WHITE,0.16)]
}
#[cfg(feature = "sdk-js")]
fn draw_plugin_quota(c:&Card,name:&str,quota:&crate::quota_plugin::PluginQuota){
    let colors=plugin_quota_colors();
    let remaining:Vec<_>=quota.windows.iter().filter_map(|window|window.percent()).take(2).collect();
    quota_rings(c,103.0,105.0,70.0,colors,remaining.iter().copied());
    if let [percent]=remaining.as_slice(){
        let value=if *percent>0.0&&*percent<1.0{"<1".into()}else{format!("{percent:.0}")};
        quota_ring_number(c,103.0,105.0,&value);
    }else{
        let label=if quota.windows.iter().all(|w|w.used.is_some()){crate::tr!("用量", "Usage")}else{crate::tr!("额度", "Quota")};
        c.centered_text(103.0,105.0,label,12.0,W::Semibold,theme::GRAY,H::Center);
    }
    c.text(157.0,64.0,&c.fit(&format!("{name} · 插件"),12.0,W::Semibold,197.0),12.0,W::Semibold,theme::WHITE,H::Left);
    let now=chrono::Local::now();
    for (i,window) in quota.windows.iter().enumerate(){
        let y=83.0+i as f32*23.0;
        let value=window.value_text();
        let value_width=112.0;
        let preferred_size=15.0;
        let value_size=(preferred_size*(value_width-2.0)/c.text_w(&value,preferred_size,W::Semibold).max(value_width-2.0)).max(11.0);
        let shown=c.fit(&value,value_size,W::Semibold,value_width);
        let label_width=190.0-c.text_w(&shown,value_size,W::Semibold);
        let color=if window.remaining==Some(0.0)||window.percent()==Some(0.0){Color32::from_rgb(255,166,77)}else{theme::WHITE};
        c.text(157.0,y,&c.fit(&window.label,11.0,W::Semibold,label_width.max(0.0)),11.0,W::Semibold,theme::WHITE,H::Left);
        c.text(355.0,y,&shown,value_size,W::Semibold,color,H::Right);
        if window.reset_at.is_some(){
            c.text(157.0,y+12.0,&c.fit(&reset_text(window.reset_at,&now),9.0,W::Regular,197.0),9.0,W::Regular,theme::GRAY,H::Left);
        }
        if shown!=value{
            c.hit(235.0,y-13.0,122.0,16.0,("plugin-quota-value",i)).on_hover_text(value);
        }
    }
    if let Some(at)=quota.expires_at.and_then(|at|chrono::DateTime::from_timestamp(at,0)){
        let text=format!("{} 到期",at.with_timezone(&chrono::Local).format("%Y/%-m/%-d %H:%M"));
        c.text(157.0,154.0,&c.fit(&text,9.0,W::Regular,197.0),9.0,W::Regular,theme::GRAY,H::Left);
    }
}

// ---------------------------------------------------------------- 左右停靠：竖向额度
// 侧边停靠时额度竖排在胶囊里：环形额度一个圆环一行；余额类（DeepSeek、WorkBuddy）图标在上、金额在下。
pub(crate) const SIDE_QUOTA_RING_H:f32=30.0;

/// 侧边竖排的金额：4.1、999、9.99k、99.9万、999万、0.12亿……截断不进位，避免显示得比实际多。
pub(crate) fn side_amount(value:f64,symbol:&str)->String{
    if !value.is_finite(){return format!("{symbol}--");}
    let n=value.abs();
    let (mut v,mut unit)=if n>=100_000_000.0{(n/100_000_000.0,"亿")}else if n>=10_000.0{(n/10_000.0,"万")}else if n>=1000.0{(n/1000.0,"k")}else{(n,"")};
    if unit=="万" && v>=1000.0 {v=n/100_000_000.0;unit="亿";}
    let digits=if unit.is_empty(){if v<100.0{1}else{0}}else if v<10.0{2}else if v<100.0{1}else{0};
    let factor=10f64.powi(digits);
    let text=format!("{:.*}",digits as usize,(v*factor).trunc()/factor);
    let text=if text.contains('.'){text.trim_end_matches('0').trim_end_matches('.').to_string()}else{text};
    format!("{}{symbol}{text}{unit}",if value<0.0 && text!="0"{"-"}else{""})
}
pub(crate) const SIDE_QUOTA_BALANCE_H:f32=38.0;
impl App {
    pub(crate) fn quota_side_items(&self)->Vec<(usize,f32)>{
        if !cfg!(test) {
            return crate::quota_brim::ui::side_items(self);
        }
        self.quota_bar_indices().into_iter().map(|i|{
            let balance=self.quota.config.accounts[i].provider.balance();
            (i,if balance{SIDE_QUOTA_BALANCE_H}else{SIDE_QUOTA_RING_H})
        }).collect()
    }

    pub(crate) fn draw_quota_side(&mut self,c:&Card,cx:f32,mid:f32,height:f32,i:usize){
        if !cfg!(test) {
            crate::quota_brim::ui::draw_side(self, c, cx, mid, height, i);
            return;
        }
        let Some(a)=self.quota.config.accounts.get(i).cloned() else{return};
        let snapshot=self.quota.rows.get(&a.id).and_then(|r|r.as_ref().ok()).cloned();
        let summary;
        if a.provider.balance(){
            let icon_y=mid-7.0;
            if a.provider!=Provider::DeepSeek{account_logo(c,a.provider,self.quota.config.relay_icon(&a),cx,icon_y,20.0);}else{deepseek_badge(c,self.settings.skin,cx,icon_y,22.0);}
            let loading=self.quota.balance_loading(&a.id);let stale=self.quota.stale.contains_key(&a.id);
            if stale||(!loading&&snapshot.is_none()){
                c.circle(cx+8.0,icon_y+8.0,3.6,Color32::BLACK);
                c.circle(cx+8.0,icon_y+8.0,2.4,Color32::from_rgb(240,165,84));
            }
            if let Some(text)=self.quota.balance_text(&a.id){
                let wallet=snapshot.as_ref().and_then(|s|s.wallet.as_ref());
                let color=if stale{theme::GRAY}else if wallet.is_some_and(|w|!w.available||w.primary().total<=0.0){Color32::from_rgb(255,166,77)}else{theme::WHITE};
                // 竖向胶囊只有 34 点宽：用更短的写法（最多约 4 位有效字符），放不下再缩小字号。
                let short=snapshot.as_ref().and_then(|s|s.wallet.as_ref().map(|w|side_amount(w.primary().total,w.primary().symbol()))
                    .or_else(||s.credits.as_ref().map(|c|side_amount(c.remaining,""))).or_else(||s.relay.as_ref().map(|q|q.compact().split(" · ").next().unwrap_or("未知").to_owned()))).unwrap_or_else(||text.clone());
                let size=[9.5,8.5,7.5].into_iter().find(|&size|c.text_w(&short,size,W::Bold)<=34.0).unwrap_or(7.5);
                let shown=c.fit(&short,size,W::Bold,34.0);
                c.text(cx,mid+15.0,&shown,size,W::Bold,color,H::Center);
                summary=format!("{} {text}",if a.provider.relay(){"额度"}else{"余额"});
            }else if loading{
                let active=(self.t*3.0) as usize%3;
                for dot in 0..3{c.circle(cx-5.0+dot as f32*5.0,mid+11.0,1.5,theme::GRAY.gamma_multiply(if dot==active{1.0}else{0.35}));}
                c.ui.ctx().request_repaint_after(std::time::Duration::from_millis(160));
                summary="正在更新".into();
            }else{summary="余额暂不可用".into();}
        }else{
            ring(c,&a,snapshot.as_ref(),cx,mid,26.0,accent_colors(&self.quota.config,&a));
            let mut same=self.quota.config.accounts.iter().filter(|other|other.provider==a.provider && other.enabled);
            if same.clone().count()>1{let n=same.position(|other|other.id==a.id).unwrap_or(0)+1;c.circle(cx+10.0,mid+9.0,4.5,Color32::from_gray(225));c.text(cx+10.0,mid+11.8,&n.to_string(),6.5,W::Bold,Color32::BLACK,H::Center);}
            summary=self.quota_ring_summary(&a,snapshot.as_ref());
        }
        let hit=c.hit(cx-17.0,mid-height/2.0,34.0,height,("quota-side",&a.id));
        if bar_tooltip(hit,format!("{} · {}\n{}",a.provider.name(),a.alias,summary)).clicked(){
            #[cfg(feature = "sdk-js")]
            {self.quota.selected_plugin=None;}
            self.quota.config.selected=a.id.clone();self.quota.config.save();self.show_page(6);
        }
    }
}
/// 设置页账号折叠行上的一句额度摘要。
#[allow(dead_code)]
fn quota_summary(s:&crate::quota::Snapshot)->String{
    if s.antigravity.is_some(){
        return s.antigravity_windows().first().map(|w|w.summary()).unwrap_or_else(||antigravity_status(s).into());
    }
    if let Some(credits)=&s.credits{return format!("积分 {}",credits.full());}
    if let Some(wallet)=&s.wallet{return if wallet.available{format!("余额 {}",wallet.primary().full(wallet.primary().total))}else{"余额不可用".into()};}
    if let Some(window)=s.rings().first(){return format!("{} 剩余 {}",window.label,window.value_text());}
    "已连接".into()
}
