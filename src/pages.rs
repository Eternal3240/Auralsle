//! 五个页面：音乐 → 专注 → 饮水 → 置物 → 待办。
//! 坐标全部是面板局部逻辑点（419×140），文字 y 是基线。

use crate::anim::{self, lerp, smoothstep, Spring};
use crate::app::{App, Cmd, Env, Phase};
use crate::mail;
use crate::paint::{self, capsule, mix, Card, H};
use crate::smtc::Transport;
use crate::theme::{self, size, W};
use eframe::egui::{self, Color32, Pos2, Rect};
use std::f32::consts::{FRAC_PI_2, TAU};

/// 剪贴板分栏一屏显示的条数。
pub(crate) const CLIP_ROWS: usize = 6;
pub(crate) const MUSIC_VOLUME_RECT: Rect = Rect::from_min_max(Pos2::new(345.0,6.0),Pos2::new(389.0,104.0));

struct TodoRowText {
    lines: Vec<String>,
    tag: String,
}

impl TodoRowText {
    fn new(c: &Card, item: &crate::model::TodoItem) -> Self {
        let tag = c.fit(&crate::model::repeat_tag(item.repeat), size::TINY, W::Regular, 56.0);
        let tag_width = if tag.is_empty() { 0.0 } else { c.text_w(&tag, size::TINY, W::Regular) + 6.0 };
        let mut lines = c.wrap(&item.text, size::BODY, W::Regular, 104.0 - tag_width, 2);
        if lines.len() == 2 {
            lines.truncate(1);
            let first = &mut lines[0];
            let rest = &item.text[first.len()..];
            if rest.starts_with(['，','。','、','；','：','！','？','）','》','】','”','’']) && first.chars().nth(1).is_some() {
                first.pop();
            } else if first.ends_with(|c: char| c.is_ascii_alphanumeric()) && rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                if let Some(space) = first.rfind(' ') { first.truncate(space + 1); }
            }
            // 标签只占第一行，续行使用完整宽度；显式换行保留在两行之间。
            let rest = &item.text[first.len()..];
            let second = c.wrap(rest.strip_prefix('\n').unwrap_or(rest), size::BODY, W::Regular, 104.0, 2);
            if let Some(line) = second.first() {
                lines.push(if second.len() == 1 { line.clone() } else { c.fit(&format!("{line}…"), size::BODY, W::Regular, 104.0) });
            }
        }
        Self { lines, tag }
    }

    fn height(&self) -> f32 {
        if self.lines.len() > 1 { 33.0 } else { 22.0 }
    }
}

fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// 由标题生成稳定的封面渐变色。
fn cover_colors(title: &str) -> (Color32, Color32) {
    let mut h: u64 = 1469598103934665603;
    for b in title.bytes() {
        h = (h ^ b as u64).wrapping_mul(1099511628211);
    }
    let palette = [
        (Color32::from_rgb(255, 94, 98), Color32::from_rgb(255, 153, 102)),
        (Color32::from_rgb(86, 204, 242), Color32::from_rgb(47, 128, 237)),
        (Color32::from_rgb(168, 85, 247), Color32::from_rgb(236, 72, 153)),
        (Color32::from_rgb(52, 211, 153), Color32::from_rgb(16, 120, 200)),
        (Color32::from_rgb(251, 191, 36), Color32::from_rgb(239, 68, 68)),
    ];
    palette[(h % palette.len() as u64) as usize]
}

/// 绘制音乐岛播放/暂停按钮：统一应用全局「播放按钮主题」（礁石/涟漪/细砂/晨雾/琉璃/墨屿/双潮/留白/光环等 10 套主题）。
fn paint_music_play_button(
    c: &Card,
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    hover: f32,
    press: f32,
    playing_t: f32,
    accent: Color32,
    icon_sz: f32,
) {
    let scale = 1.0 - 0.08 * press + 0.03 * hover;
    let p_card = c.scaled(cx, cy, scale);
    let x = cx - w * 0.5;
    let y = cy - h * 0.5;
    let from = crate::skin_paint::shape_count(p_card.ui.ctx(), p_card.painter.layer_id());
    let cfg = crate::auralsle_ai_status::config::get();
    let theme_tt = crate::auralsle_music::TransportTheme::from_setting(&cfg.auralsle_transport_theme);
    let lum = 0.299 * (accent.r() as f32) + 0.587 * (accent.g() as f32) + 0.114 * (accent.b() as f32);
    let on_accent = if lum > 148.0 { Color32::from_rgb(20, 26, 30) } else { Color32::WHITE };
    let tonal = paint::mix(accent, Color32::from_rgb(32, 36, 44), 0.62);
    let p_ink = crate::auralsle_music::draw_transport_button_surface(
        &p_card,
        4,
        crate::auralsle_music::DRect::new(x, y, w, h),
        theme_tt,
        accent,
        on_accent,
        Color32::WHITE,
        tonal,
        paint::mix(accent, Color32::WHITE, 0.22),
        1.0_f32.min(playing_t.max(0.0)),
        hover,
    );
    if playing_t >= 0.88 {
        let bar_w = (icon_sz * 0.25).clamp(2.6, 3.4);
        let bar_h = icon_sz.clamp(9.5, 13.0);
        let gap = (icon_sz * 0.26).clamp(2.8, 3.6);
        let br = bar_w * 0.48;
        p_card.fill(cx - gap * 0.5 - bar_w, cy - bar_h * 0.5, bar_w, bar_h, br, p_ink);
        p_card.fill(cx + gap * 0.5, cy - bar_h * 0.5, bar_w, bar_h, br, p_ink);
    } else {
        paint::play_pause(&p_card, cx, cy, icon_sz, playing_t, p_ink);
    }
    if !cfg!(test) {
        crate::skin_paint::tone_since(p_card.ui.ctx(), p_card.painter.layer_id(), from, |col, _| col);
    }
}

/// 统一绘制应用全局「进度条风格与游标」设置的音乐进度条（适用于所有音乐岛 UI 样式）。
fn paint_themed_music_progress_bar(
    c: &Card,
    bx: f32,
    by: f32,
    bw: f32,
    frac: f32,
    fg: Color32,
    playing: bool,
    time_secs: f64,
) {
    let cfg = crate::auralsle_ai_status::config::get();
    let bar_style = crate::auralsle_music::BarStyle::from_setting(&cfg.auralsle_bar_style);
    let thumb_style = if cfg.auralsle_thumb_enabled {
        crate::auralsle_music::ThumbStyle::from_setting(&cfg.auralsle_thumb_style)
    } else {
        crate::auralsle_music::ThumbStyle::None
    };
    let phase = if playing { ((time_secs * 0.85) % 1.0) as f32 } else { 0.0 };
    let wave = if playing { 1.0 } else { 0.0 };
    let spin = if playing && cfg.auralsle_thumb_spin { ((time_secs * 0.25) % 1.0) as f32 } else { 0.0 };
    let from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
    crate::auralsle_music::draw_progress_bar(
        c,
        crate::auralsle_music::DRect::new(bx, by - 6.0, bw, 12.0),
        frac,
        phase,
        0.52,
        9.0,
        wave,
        spin,
        fg,
        Color32::from_white_alpha(32),
        paint::alpha(fg, 0.72),
        bar_style,
        thumb_style,
    );
    if !cfg!(test) {
        crate::skin_paint::tone_since(c.ui.ctx(), c.painter.layer_id(), from, |col, _| col);
    }
}

impl App {
    // ================= 音乐 =================
    /// 从当前正在播放的真实专辑封面像素中提取双主色调（左上高光色 + 右下氛围色，自动提升过暗或低饱和像素的明度与饱和度；无封面时回退到歌名哈希色板，需求 13）。
    pub(crate) fn extract_artwork_colors(&self) -> (Color32, Color32) {
        if !cfg!(test) && self.settings.skin != crate::model::Skin::LiquidGlass {
            let dcfg = crate::auralsle_ai_status::config::get();
            if matches!(dcfg.auralsle_color_source.as_str(), "Custom" | "System") {
                let (pal, _) = crate::auralsle_music::resolve_palette(&dcfg, None);
                let ca = pal.accent;
                let cb = mix(pal.accent, pal.background, 0.42);
                return (ca, cb);
            }
        }
        static ART_COL_CACHE: std::sync::OnceLock<std::sync::Mutex<(usize, String, (Color32, Color32))>> = std::sync::OnceLock::new();
        let art_ptr = self.music_artwork.as_ref().map(|(img, _)| std::sync::Arc::as_ptr(img) as usize).unwrap_or(0);
        if !cfg!(test) {
            let mtx = ART_COL_CACHE.get_or_init(|| std::sync::Mutex::new((0, String::new(), (Color32::TRANSPARENT, Color32::TRANSPARENT))));
            if let Ok(g) = mtx.lock() {
                if g.0 == art_ptr && g.1 == self.media.title && g.2.0 != Color32::TRANSPARENT {
                    return g.2;
                }
            }
        }
        let (mut ca, mut cb) = if !self.media.title.is_empty() {
            cover_colors(&self.media.title)
        } else {
            (Color32::from_rgb(56, 189, 248), Color32::from_rgb(168, 85, 247))
        };
        if let Some((img, _)) = &self.music_artwork {
            let [w, h] = img.size;
            if w >= 8 && h >= 8 && img.pixels.len() >= w * h {
                let sample_region = |x0: usize, y0: usize, x1: usize, y1: usize| -> Color32 {
                    let (mut r_sum, mut g_sum, mut b_sum, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    let step_x = ((x1 - x0) / 6).max(1);
                    let step_y = ((y1 - y0) / 6).max(1);
                    let mut y = y0;
                    while y < y1 {
                        let mut x = x0;
                        while x < x1 {
                            let px = img.pixels[y * w + x];
                            r_sum += px.r() as u64;
                            g_sum += px.g() as u64;
                            b_sum += px.b() as u64;
                            cnt += 1;
                            x += step_x;
                        }
                        y += step_y;
                    }
                    if cnt == 0 {
                        return Color32::from_rgb(86, 204, 242);
                    }
                    let (mut r, mut g, mut b) = (
                        (r_sum / cnt) as f32,
                        (g_sum / cnt) as f32,
                        (b_sum / cnt) as f32,
                    );
                    let max_c = r.max(g).max(b);
                    let min_c = r.min(g).min(b);
                    let avg = (r + g + b) / 3.0;
                    if max_c - min_c < 28.0 {
                        r = (r - avg) * 1.65 + avg;
                        g = (g - avg) * 1.65 + avg;
                        b = (b - avg) * 1.65 + avg;
                    }
                    let boost = if max_c < 135.0 { 145.0 / max_c.max(24.0) } else { 1.0 };
                    Color32::from_rgb(
                        (r * boost).clamp(48.0, 255.0) as u8,
                        (g * boost).clamp(48.0, 255.0) as u8,
                        (b * boost).clamp(48.0, 255.0) as u8,
                    )
                };
                let p1 = sample_region(w / 8, h / 8, w / 2, h / 2);
                let p2 = sample_region(w / 2, h / 2, w * 7 / 8, h * 7 / 8);
                ca = mix(ca, p1, 0.78);
                cb = mix(cb, p2, 0.78);
            }
        }
        if !cfg!(test) {
            if let Some(mtx) = ART_COL_CACHE.get() {
                if let Ok(mut g) = mtx.lock() {
                    *g = (art_ptr, self.media.title.clone(), (ca, cb));
                }
            }
        }
        (ca, cb)
    }

    /// 统一获取当前音乐页面应展示的实时歌词文本（修复图六红框显示固定占位词的问题）。
    #[allow(dead_code)]
    pub(crate) fn current_music_lyric_text(&self) -> (String, f32) {
        let np = &self.media;
        if np.title.is_empty() {
            return ("♪ 播放音乐后在此处同步滚动显示歌词".to_owned(), 1.0);
        }
        if let Some(lyrics) = &self.ly.lyrics {
            if !lyrics.lines.is_empty() {
                let pos = self.lyric_position();
                let idx = if lyrics.synced {
                    lyrics.index_at(pos).unwrap_or(0)
                } else {
                    0
                };
                let anim_idx = self
                    .clipboard
                    .is_enabled()
                    .then_some(idx as f32)
                    .unwrap_or(idx as f32);
                let _ = anim_idx;
                if let Some(line) = lyrics.lines.get(idx) {
                    let t = line.text.trim();
                    if !t.is_empty() {
                        return (t.to_owned(), 1.0);
                    }
                }
                if let Some(first_non_empty) = lyrics.lines.iter().find(|l| !l.text.trim().is_empty()) {
                    return (first_non_empty.text.trim().to_owned(), 0.9);
                }
            }
        }
        if self.ly.loading {
            return ("正在同步当前歌曲歌词…".to_owned(), 0.85);
        }
        if let Some(err) = &self.ly.error {
            return (format!("{} · 点击此处重新匹配歌词", err.label()), 0.85);
        }
        if !np.artist.is_empty() {
            (format!("♪ {} — {}", np.title, np.artist), 0.92)
        } else {
            (format!("♪ {}", np.title), 0.92)
        }
    }



    /// 音乐岛样式 2：黑胶唱片机 (Vinyl Studio Deck) — 修复图四：
    /// 取消外部方框遮罩与粗白圈，直接绘制与原白色圆同等大小（直径 52px，半径 26px）的大圆形专辑图 + 唱臂 + 旋律电平表 + 精简底部播控
    #[allow(dead_code)]

    pub(crate) fn page_music(&mut self, c: &Card, _env: &Env, cmds: &mut Vec<Cmd>) {
        if !cfg!(test) {
            self.page_music_auralsle(c, _env, cmds);
            return;
        }
        let np=self.media.clone();
        let has=!np.title.is_empty();
        let with_lyrics=has && self.show_lyrics;
        let ctx=c.ui.ctx().clone();
        let playing_t=ctx.animate_bool_with_time(egui::Id::new("np-playing"),np.playing,0.22);
        let (classic_acc_a, _) = if has {
            self.extract_artwork_colors()
        } else {
            (theme::WHITE, theme::WHITE)
        };
        let art_x = 44.0;
        let art_size = if with_lyrics { 44.0 } else { 62.0 };
        let art_y = if with_lyrics { 23.0 } else { 13.0 };
        if let Some((image,texture))=&self.music_artwork {
            let [w,h]=image.size;
            let (uw,vh)=if w>h {(h as f32/w as f32,1.0)}else{(1.0,w as f32/h as f32)};
            let uv=Rect::from_center_size(Pos2::new(0.5,0.5),egui::vec2(uw,vh));
            c.painter.add(egui::epaint::RectShape::filled(c.rect(art_x,art_y,art_size,art_size),10.0*c.s,Color32::WHITE).with_texture(texture.id(),uv));
        } else if has {
            let (a,b)=cover_colors(&np.title);
            let cc=c.clipped(art_x,art_y,art_size,art_size);
            cc.vgrad(art_x,art_y,art_size,art_size,10.0,a,b);
            paint::note(&cc,art_x+art_size/2.0,art_y+art_size/2.0,art_size*0.39,Color32::from_white_alpha(235));
        } else {
            c.fill(44.0,13.0,62.0,62.0,13.0,Color32::from_rgb(25,25,27));
            paint::note(c,75.0,44.0,26.0,Color32::from_rgb(110,110,114));
        }
        if has && !cfg!(test) && c.hit(art_x, art_y, art_size, art_size, "classic-art-open").on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::locale::tx("点击跳转到音乐软件")).clicked() {
            crate::auralsle_music::focus_player_source(&np.source);
        }

        if !has {
            c.text(121.0,47.0,"暂无音乐",14.0,W::Bold,theme::WHITE,H::Left);
        } else {
            let text_x=if with_lyrics {99.0}else{121.0};
            let text_width=if with_lyrics {123.0}else{220.0};
            let title_size=if with_lyrics {12.0}else{14.0};
            c.text(text_x,if with_lyrics {41.0}else{53.0},&c.fit(&np.title,title_size,W::Bold,text_width),title_size,W::Bold,theme::WHITE,H::Left);
            c.text(text_x,if with_lyrics {57.0}else{67.0},&c.fit(&np.artist,size::BODY,W::Regular,text_width),size::BODY,W::Regular,theme::GRAY,H::Left);
            if with_lyrics {self.draw_music_lyrics(c);}
        }

        let tc=if has {theme::WHITE}else{Color32::from_rgb(78,78,82)};
        let (bx,bw,by)=if with_lyrics {
            (44.0,176.0,82.0)
        } else {
            (96.0,221.0,92.6)
        };
        let bar=c.hit_drag(bx-4.0,by-7.0,bw+8.0,14.0,"m-seek");
        let seek_position=if has && np.duration>0.0 && (bar.is_pointer_button_down_on() || bar.clicked() || bar.drag_stopped()) {
            bar.interact_pointer_pos().or_else(||ctx.input(|i|i.pointer.interact_pos()))
                .map(|pointer|((c.to_local(pointer).x-bx)/bw).clamp(0.0,1.0) as f64*np.duration)
        }else{None};
        let pending_position=self.music_seek_ui.as_ref().filter(|(_,title)|*title==np.title).map(|(target,_)|*target);
        let restart=self.music_restart_at.filter(|at|self.t<at+1.5).map(|at|(self.t-at).max(0.0));
        let position=seek_position.or(pending_position).unwrap_or_else(||match restart {
            Some(fresh) if np.position>fresh+1.0=>fresh,
            _=>np.position,
        });
        let frac=if np.duration>0.0 {(position/np.duration).clamp(0.0,1.0) as f32}else{0.0};
        let (time_y,time_size,right)=if with_lyrics {
            (100.0,10.0,220.0)
        } else {
            (97.0,15.0,375.0)
        };
        c.text(art_x,time_y,&mmss(position),time_size,W::Regular,tc,H::Left);
        let remaining=if has && np.duration<=0.0{"--:--".into()}else{format!("-{}",mmss((np.duration-position).max(0.0)))};
        c.text(right,time_y,&remaining,time_size,W::Regular,tc,H::Right);
        let (bh,_)=c.hover_t(&bar);
        let bh=if has {bh}else{0.0};
        let th=lerp(3.5,5.0,bh);
        c.fill(bx,by-th/2.0,bw,th,th/2.0,if has {Color32::from_gray(90)}else{theme::TRACK});
        #[cfg(windows)]
        let glass_ctrl = self.glass_controls_ready();
        #[cfg(windows)]
        if glass_ctrl && has {
            c.material_control(&bar, c.rect(bx + bw * frac - 14.0, by - 10.0, 28.0, 20.0), 10.0, crate::material::ControlRole::Seek);
        }
        if self.settings.skin==crate::model::Skin::Fluid {
            let head=bx+bw*frac;
            let hot=if bar.is_pointer_button_down_on(){1.0}else if np.playing{0.62}else{0.45};
            if has && frac>0.0 {
                c.fill(bx,by-th/2.0,bw*frac,th,th/2.0,self.fluid.tint_color(0.78));
                paint::chase(c,bx,head,by,th,self.fluid.tint_color(0.30),hot);
            }
            if c.live {
                let pos=c.pos(head,by)-self.fluid_origin;
                self.fluid.set_seek((has && frac>0.0).then_some((pos.x,pos.y)),hot);
            }
        } else if !cfg!(test) {
            paint_themed_music_progress_bar(c, bx, by, bw, frac, classic_acc_a, np.playing, self.t);
        } else {
            if frac>0.0 {c.fill(bx,by-th/2.0,(bw*frac).max(th),th,th/2.0,theme::WHITE);}
            if bh>0.01 {c.faded(bh).circle(bx+bw*frac,by,4.5,theme::WHITE);}
        }
        if bar.clicked() || bar.drag_stopped() {
            if let Some(position)=seek_position {
                self.music_seek_ui=Some((position,np.title.clone()));
                self.music_seek_quiet_until=self.t+2.5;
                cmds.push(Cmd::Media(Transport::Seek(position)));
            }
        }

        let y = 118.0;
        let ic=if has {theme::WHITE}else{Color32::from_rgb(88,88,92)};
        if !cfg!(test) {
            crate::auralsle_ai_status::ui::paint_glare_hover(c, art_x, art_y, art_size, art_size, 10.0, Color32::from_rgb(244, 114, 182));
        }
        let cur_local = self.cursor_local;
        let btn=|x:f32,w:f32,id:&str| {
            let response=c.hit(x-w/2.0,y-12.0,w,24.0,id);
            let (hover,pressed)=c.hover_t(&response);
            let mag = if cfg!(test) { egui::Vec2::ZERO } else { crate::auralsle_ai_status::ui::magnet_offset(cur_local, Pos2::new(x, y), 24.0, 3.2) };
            if has && hover>0.01 {crate::auralsle_music::paint_music_trigger_circle(&c.faded(hover), x + mag.x, y + mag.y, 12.5, classic_acc_a, hover, false);}
            (response,c.shifted(mag.x, mag.y).scaled(x,y,1.0-0.1*pressed))
        };
        let (lyrics_button,lyrics_card)=btn(74.0,26.0,"m-lyr");
        #[cfg(windows)]
        if glass_ctrl {
            c.material_circle_with_role(&lyrics_button, 74.0, y, 13.0, crate::material::ControlRole::Lyric);
        }
        lyrics_card.text(74.0,y+5.0,"词",14.0,W::Semibold,if !has {ic}else if self.show_lyrics {theme::WHITE}else{theme::GRAY},H::Center);
        let (previous,previous_card)=btn(162.0,30.0,"m-prev");
        #[cfg(windows)]
        if glass_ctrl {
            c.material_circle_with_role(&previous, 162.0, y, 14.0, crate::material::ControlRole::Prev);
        }
        paint::skip(&previous_card,162.0,y,-1.0,ic);
        let (play,play_card)=btn(210.5,30.0,"m-play");
        #[cfg(windows)]
        if glass_ctrl {
            c.material_circle_with_role(&play, 210.5, y, 15.0, crate::material::ControlRole::Play);
        }
        if cfg!(test) {
            paint::play_pause(&play_card,211.0,y,15.0,playing_t,ic);
        } else {
            let (p_hov, p_press) = c.hover_t(&play);
            paint_music_play_button(c, 211.0, y, 30.0, 24.0, p_hov, p_press, playing_t, classic_acc_a, 13.0);
        }
        let (next,next_card)=btn(258.0,30.0,"m-next");
        #[cfg(windows)]
        if glass_ctrl {
            c.material_circle_with_role(&next, 258.0, y, 14.0, crate::material::ControlRole::Next);
        }
        paint::skip(&next_card,258.0,y,1.0,ic);
        let (volume_button,volume_card)=btn(367.0,26.0,"m-volume");
        #[cfg(windows)]
        if glass_ctrl {
            c.material_circle_with_role(&volume_button, 367.0, y, 13.0, crate::material::ControlRole::Volume);
        }
        let (volume,muted)=self.music_volume_ui.unwrap_or((0,false));
        paint::speaker(&volume_card,367.0,y,muted,if self.music_volume_ui.is_some(){ic}else{theme::GRAY});
        let hint=if self.music_volume_ui.is_some(){format!("音乐应用音量 {volume}%{} · 点击展开 · 滚轮调节",if muted{"（已静音）"}else{""})}else{"暂无可调节的音乐音频会话".into()};
        let volume_button=volume_button.on_hover_text(hint);
        if c.live && has && self.music_volume_ui.is_some() {
            if volume_button.clicked(){self.music_volume_open=!self.music_volume_open;}
            if volume_button.hovered(){
                    let delta=c.ui.ctx().input(|i|i.raw_scroll_delta.y);
                    if delta.abs()>0.5 {
                        self.change_music_volume(Transport::SetVolume((volume as f32+delta/120.0*4.0).round().clamp(0.0,100.0) as u32),cmds);
                    }
            }
        }
        if has {
            if previous.clicked() {self.music_restart_at=Some(self.t);self.music_seek_ui=None;cmds.push(Cmd::Media(Transport::Prev));}
            if play.clicked() {cmds.push(Cmd::Media(Transport::Toggle));}
            if next.clicked() {self.music_restart_at=Some(self.t);self.music_seek_ui=None;cmds.push(Cmd::Media(Transport::Next));}
        }
        if lyrics_button.on_hover_text(crate::locale::tx(if self.show_lyrics {"隐藏歌词"}else{"显示歌词"})).clicked() {
            if !has {self.say("先放一首歌吧");}
            else {
                self.show_lyrics=!self.show_lyrics;
                self.settings.lyrics_enabled=self.show_lyrics;
                self.settings.save();
            }
        }
        // 岛上歌词是横向的，只在顶部停靠时提供。
        if has && !self.side() {
            let pill_rest = if self.settings.island_lyrics {
                crate::auralsle_music::music_pause_pill_fill(classic_acc_a, 0.35, true)
            } else {
                crate::auralsle_music::music_pause_pill_fill(classic_acc_a, 0.0, true)
            };
            let pill_hov = crate::auralsle_music::music_pause_pill_fill(classic_acc_a, 1.0, true);
            let pill_y = y - 10.0;
            let (button,button_card)=capsule(c,279.0,pill_y,68.0,20.0,"m-island-lyrics",pill_rest,pill_hov);
            #[cfg(windows)]
            if glass_ctrl {
                c.material_control(&button, c.rect(279.0, pill_y, 68.0, 20.0), 10.0, crate::material::ControlRole::IslandLyrics);
            }
            button_card.text(313.0,y+4.0,"岛上歌词",10.0,W::Semibold,if self.settings.island_lyrics {theme::WHITE}else{theme::GRAY},H::Center);
            if button.on_hover_text(crate::locale::tx(if self.settings.island_lyrics {"关闭收起时的歌词"}else{"收起时显示当前歌词"})).clicked() {
                self.settings.island_lyrics=!self.settings.island_lyrics;
                self.settings.save();
            }
        }
    }

    fn change_music_volume(&mut self,command:Transport,cmds:&mut Vec<Cmd>){
        let Some((volume,_))=self.music_volume_ui else{return;};
        let next=match command{Transport::SetVolume(v)=>(v,false),Transport::SetMute(muted)=>(volume,muted),_=>return};
        if self.music_volume_ui==Some(next){return;}
        self.music_volume_ui=Some(next);
        self.music_volume_quiet_until=self.t+0.9;
        cmds.push(Cmd::MusicVolume(command,self.media.source.clone()));
    }

    /// Auralsle 灵屿音乐岛（完整复刻排版插值、自定义布局、封面磨砂取色、发光歌词、8 款进度条与 10 套播控主题）。
    fn page_music_auralsle(&mut self, c: &Card, _env: &Env, cmds: &mut Vec<Cmd>) {
        use crate::auralsle_music::{self, BarStyle, CardInput, ThumbStyle, TransportTheme};

        let ctx = c.ui.ctx().clone();
        let cfg = crate::auralsle_ai_status::config::get();
        let np = self.media.clone();
        let has = !np.title.trim().is_empty();
        let w = crate::app::PW;

        let (geometry, custom_opt) = auralsle_music::active_geometry(&cfg, w, self.auralsle_music_mix);
        let bar_style = custom_opt
            .as_ref()
            .map(|l| BarStyle::from_setting(&l.bar_style))
            .unwrap_or_else(|| BarStyle::from_setting(&cfg.auralsle_bar_style));
        let thumb_en = custom_opt
            .as_ref()
            .map(|l| l.thumb_enabled)
            .unwrap_or(cfg.auralsle_thumb_enabled);
        let thumb_style = if thumb_en {
            custom_opt
                .as_ref()
                .map(|l| ThumbStyle::from_setting(&l.thumb_style))
                .unwrap_or_else(|| ThumbStyle::from_setting(&cfg.auralsle_thumb_style))
        } else {
            ThumbStyle::None
        };
        let thumb_spin = custom_opt
            .as_ref()
            .map(|l| l.thumb_spin)
            .unwrap_or(cfg.auralsle_thumb_spin);
        let transport_theme = custom_opt
            .as_ref()
            .map(|l| TransportTheme::from_setting(&l.transport_theme))
            .unwrap_or_else(|| TransportTheme::from_setting(&cfg.auralsle_transport_theme));

        // 提取当前歌词、译文/下一句、逐字进度与换句平滑上浮 phase
        let (cur_line, sec_line, highlight, line_idx) = if has && self.show_lyrics {
            if let Some(lyrics) = &self.ly.lyrics {
                if !lyrics.lines.is_empty() {
                    let pos = self.lyric_position();
                    let k_pos = self.karaoke_position();
                    let line_found = if lyrics.synced {
                        lyrics.index_at(pos)
                    } else {
                        Some(((pos.max(0.0) / 4.0) as usize) % lyrics.lines.len())
                    };
                    let idx = line_found.unwrap_or(0);
                    let cur_s = lyrics
                        .lines
                        .get(idx)
                        .map(|l| crate::lyrics::normalize_lyric_whitespace(&l.text))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "···".to_owned());
                    let trans_s = if cfg.auralsle_show_translation {
                        lyrics
                            .lines
                            .get(idx)
                            .and_then(|l| l.translation.as_ref())
                            .map(|s| crate::lyrics::normalize_lyric_whitespace(s))
                            .filter(|s| !s.is_empty())
                    } else {
                        None
                    };
                    let next_s = if cfg.auralsle_chinese_two_line {
                        lyrics
                            .lines
                            .iter()
                            .skip(idx + 1)
                            .find(|l| !l.text.trim().is_empty())
                            .map(|l| crate::lyrics::normalize_lyric_whitespace(&l.text))
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    let secondary = trans_s.unwrap_or(next_s);
                    let cur_t1 = crate::app::App::next_distinct_lyric_time(&lyrics.lines, idx, 3.5, np.duration as f32);
                    let prog = if !lyrics.synced {
                        0.88
                    } else if line_found.is_none() {
                        0.0
                    } else {
                        lyrics.lines.get(idx).map_or(1.0, |l| l.word_progress(cur_t1, k_pos))
                    };
                    (cur_s, secondary, prog, idx)
                } else {
                    ("等待歌词同步".to_owned(), String::new(), 1.0, 0)
                }
            } else {
                ("正在匹配同步歌词…".to_owned(), String::new(), 1.0, 0)
            }
        } else if has {
            ("歌词已关闭".to_owned(), "点击右下角设置或切换开启".to_owned(), 1.0, 0)
        } else {
            (String::new(), String::new(), 1.0, 0)
        };

        let age_id = egui::Id::new("auralsle-lyric-age-idx");
        let age_t0_id = egui::Id::new("auralsle-lyric-age-t0");
        let prev_idx = ctx.data(|d| d.get_temp::<usize>(age_id));
        if prev_idx != Some(line_idx) {
            ctx.data_mut(|d| {
                d.insert_temp(age_id, line_idx);
                d.insert_temp(age_t0_id, self.t);
            });
        }
        let changed_at = ctx.data(|d| d.get_temp::<f64>(age_t0_id)).unwrap_or(self.t - 1.0);
        let age_phase = ((self.t - changed_at).max(0.0) / 0.18).clamp(0.0, 1.0) as f32;

        let pending_position = self
            .music_seek_ui
            .as_ref()
            .filter(|(_, title)| *title == np.title)
            .map(|(target, _)| *target);
        let restart = self
            .music_restart_at
            .filter(|at| self.t < at + 1.5)
            .map(|at| (self.t - at).max(0.0));
        let position = pending_position.unwrap_or_else(|| match restart {
            Some(fresh) if np.position > fresh + 1.0 => fresh,
            _ => np.position,
        });

        let fallback_tint = if has {
            Some(cover_colors(&np.title).0)
        } else {
            None
        };

        let live_h = self.h.pos.max(24.0);
        let live_w = self.w.pos.max(w);
        let base_r = if self.settings.island_shape == crate::model::IslandShape::Pill { 26.0 } else { 14.0 };
        let card_radius = (live_w.min(live_h) * 0.5).min(base_r);
        let k_pos_card = self.karaoke_position();
        let audio_share_active = if cfg!(test) {
            false
        } else {
            let lcfg = crate::lan_share::config();
            let ast = crate::lan_share::audio_status();
            ast.capturing
                || ast.uplink_active
                || !ast.listeners.is_empty()
                || lcfg.audio_broadcast_mode != 0
                || !lcfg.audio_send_targets.is_empty()
                || !lcfg.audio_listen_sources.is_empty()
        };
        let events = auralsle_music::paint_auralsle_music_card(
            c,
            &cfg,
            &mut self.auralsle_blur_cache,
            &CardInput {
                width: w,
                surface_height: live_h,
                card_radius,
                time_secs: self.t,
                title: &np.title,
                artist: &np.artist,
                has_track: has,
                playing: np.playing,
                position,
                duration: np.duration,
                lyric: &cur_line,
                secondary: &sec_line,
                highlight,
                lyric_words: self.ly.lyrics.as_ref().filter(|l| l.synced).and_then(|l| l.lines.get(line_idx)).filter(|ln| !ln.words.is_empty() && crate::lyrics::normalize_lyric_whitespace(&ln.text) == cur_line).map(|ln| ln.words.as_slice()),
                karaoke_secs: k_pos_card,
                lyric_age_phase: age_phase,
                artwork: self.music_artwork.as_ref(),
                artwork_tint: fallback_tint,
                volume_level: self.music_volume_ui,
                audio_share_active,
                liked: self.auralsle_music_liked,
                shuffle_mode: self.auralsle_music_shuffle,
                pinned: self.hold_open,
                geometry,
                bar_style,
                thumb_style,
                thumb_spin,
                transport_theme,
                allow_seek_and_buttons: true,
                skip_surface: !cfg!(test),
                id_salt: "auralsle-live-card",
            },
        );

        if let Some(pos_seek) = events.seek_to {
            if has && np.duration > 0.0 {
                self.music_seek_ui = Some((pos_seek, np.title.clone()));
                self.music_seek_quiet_until = self.t + 2.5;
                cmds.push(Cmd::Media(Transport::Seek(pos_seek)));
            }
        }
        if let Some(delta) = events.volume_wheel_delta {
            if let Some((vol, _)) = self.music_volume_ui {
                self.change_music_volume(
                    Transport::SetVolume((vol as f32 + delta / 120.0 * 4.0).round().clamp(0.0, 100.0) as u32),
                    cmds,
                );
            }
        }
        if events.header_clicked && has {
            auralsle_music::focus_player_source(&np.source);
        }
        if events.pin_clicked {
            self.hold_open = !self.hold_open;
            self.hover_lock = false;
            self.leave_since = None;
            self.forced_open_until = 0.0;
        }
        if events.home_clicked {
            let next = self
                .active_page_order()
                .into_iter()
                .find(|&p| {
                    p != 0
                        && self.is_page_currently_visible(p)
                        && matches!(p, crate::app::TIME_ISLAND_PAGE | crate::app::PERFORMANCE_PAGE | crate::app::CALENDAR_PAGE)
                })
                .or_else(|| {
                    self.active_page_order()
                        .into_iter()
                        .find(|&p| p != 0 && self.is_page_currently_visible(p))
                });
            if let Some(p) = next {
                self.lyric_capsule_suppressed_for_main = true;
                self.show_page(p);
            } else {
                self.lyric_capsule_suppressed_for_main = true;
                self.open = false;
                self.forced_open_until = 0.0;
            }
            self.say(crate::locale::tx("已切回主岛（点音乐图标可回到歌词岛）"));
        }
        if let Some(bid) = events.clicked_button {
            match bid {
                2 => {
                    self.auralsle_music_shuffle = self.auralsle_music_shuffle.wrapping_add(1) % 2;
                    self.say(if self.auralsle_music_shuffle == 0 {
                        "已切换：随机播放模式"
                    } else {
                        "已切换：顺序循环模式"
                    });
                }
                9 => {
                    self.auralsle_music_liked = !self.auralsle_music_liked;
                    self.say(if self.auralsle_music_liked {
                        "已标记喜欢"
                    } else {
                        "已取消喜欢"
                    });
                }
                16 => {
                    self.music_audio_cast_open = !self.music_audio_cast_open;
                    self.music_volume_open = false;
                }
                3 if has => {
                    self.music_restart_at = Some(self.t);
                    self.music_seek_ui = None;
                    cmds.push(Cmd::Media(Transport::Prev));
                }
                4 if has => {
                    cmds.push(Cmd::Media(Transport::Toggle));
                }
                5 if has => {
                    self.music_restart_at = Some(self.t);
                    self.music_seek_ui = None;
                    cmds.push(Cmd::Media(Transport::Next));
                }
                6 => {
                    let next_tr = !cfg.auralsle_show_translation;
                    crate::auralsle_ai_status::config::update(|c| c.auralsle_show_translation = next_tr);
                }
                7 => {
                    self.settings_tab = 1;
                    self.open_settings();
                }
                _ => {}
            }
        }

        // 在 Auralsle 音量/投送按钮上方弹出与音乐岛主题完全一致的浮层（无外围白色描边）
        if !cfg!(test) {
            let (music_pal, _) = auralsle_music::resolve_palette(
                &cfg,
                self.music_artwork.as_ref().map(|(img, _)| img.as_ref()),
            );
            let theme_base = if cfg.auralsle_capsule_dynamic_color {
                crate::paint::mix(music_pal.background, music_pal.accent, 0.08)
            } else {
                self.lifecycle_theme_colors().0
            };
            let pop_bg = Color32::from_rgba_unmultiplied(
                theme_base.r(),
                theme_base.g(),
                theme_base.b(),
                252,
            );
            let pop_luma = 0.299 * pop_bg.r() as f32 + 0.587 * pop_bg.g() as f32 + 0.114 * pop_bg.b() as f32;
            let is_light_pop = pop_luma > 155.0;
            let pop_ink = if is_light_pop {
                Color32::from_rgb(24, 28, 36)
            } else if cfg.auralsle_capsule_dynamic_color {
                music_pal.text
            } else {
                theme::WHITE
            };
            let pop_muted = if is_light_pop {
                Color32::from_rgba_unmultiplied(24, 28, 36, 155)
            } else {
                Color32::from_rgba_unmultiplied(pop_ink.r(), pop_ink.g(), pop_ink.b(), 155)
            };
            let pop_accent = if cfg.auralsle_capsule_dynamic_color {
                music_pal.accent
            } else {
                Color32::from_rgb(56, 189, 248)
            };
            let acc_luma = 0.299 * pop_accent.r() as f32 + 0.587 * pop_accent.g() as f32 + 0.114 * pop_accent.b() as f32;
            let pop_accent_ink = if acc_luma > 165.0 { Color32::from_rgb(20, 24, 30) } else { theme::WHITE };
            let chip_idle = if is_light_pop {
                Color32::from_black_alpha(18)
            } else {
                Color32::from_white_alpha(20)
            };
            let chip_idle_hov = if is_light_pop {
                Color32::from_black_alpha(30)
            } else {
                Color32::from_white_alpha(36)
            };
            let row_bg = if is_light_pop {
                Color32::from_black_alpha(12)
            } else {
                Color32::from_white_alpha(14)
            };

            let cast_anim = ctx.animate_bool_with_time(
                egui::Id::new("auralsle-music-cast-open"),
                self.music_audio_cast_open,
                0.15,
            );
            let trigger_opt = geometry
                .buttons
                .iter()
                .find(|(id, r)| *id == 16 && r.w > 1.0)
                .map(|(_, r)| c.rect(r.x, r.y, r.w, r.h));
            if cast_anim > 0.01 {
                let lcfg = crate::lan_share::config();
                let ast_pop = crate::lan_share::audio_status();
                let mut cast_rows: Vec<(String, String, bool)> = Vec::new();
                for mob in crate::lan_share::connected_mobile_list() {
                    let nm = if mob.device_name.trim().is_empty() { "手机".to_owned() } else { mob.device_name };
                    cast_rows.push((format!("mob:{}", mob.key), format!("📱 {nm}"), true));
                }
                for peer in crate::lan_share::online_peers().into_iter().filter(|p| !p.is_localsend()) {
                    cast_rows.push((peer.id, format!("💻 {}", peer.name), false));
                }
                let devs_id = egui::Id::new("cast_popover_outs_cache");
                let outs = ctx.data(|d| d.get_temp::<Vec<crate::lan_share::audio_sync::AudioOutputDevice>>(devs_id))
                    .unwrap_or_else(|| {
                        let list = crate::lan_share::audio_list_output_devices();
                        ctx.data_mut(|d| d.insert_temp(devs_id, list.clone()));
                        list
                    });
                let mixer_apps = if self.music_cast_mixer_tab {
                    let now_t = ctx.input(|i| i.time);
                    if now_t - self.music_cast_mixer_cache.0 >= 0.6 {
                        self.music_cast_mixer_cache = (now_t, crate::lan_share::audio_list_app_volumes());
                    }
                    self.music_cast_mixer_cache.1.clone()
                } else {
                    Vec::new()
                };
                let content_h = if self.music_cast_mixer_tab {
                    let rows_h = if mixer_apps.is_empty() { 26.0 } else { (mixer_apps.len().min(4) as f32) * 26.0 };
                    42.0 + rows_h
                } else {
                    let lan_h = if cast_rows.is_empty() {
                        20.0
                    } else {
                        (cast_rows.len().min(2) as f32) * 23.0
                    };
                    let out_h = if outs.is_empty() { 9.0 } else { 45.0 };
                    71.0 + lan_h + out_h
                };
                let pw = 296.0_f32.min(w - 24.0);
                let ph = content_h.min((live_h - 18.0).max(120.0));
                let px = (w - pw) * 0.5;
                let py = ((live_h - ph) * 0.5 - 6.0).max(6.0);
                let panel_rect = c.rect(px, py, pw, ph);
                if self.music_audio_cast_open
                    && ctx.input(|i| {
                        i.pointer.any_pressed()
                            && i.pointer.interact_pos().is_some_and(|p| {
                                !panel_rect.contains(p)
                                    && !trigger_opt.is_some_and(|tr| tr.contains(p))
                            })
                    })
                {
                    self.music_audio_cast_open = false;
                }
                let pop = c.faded(cast_anim);
                let pop = if self.music_audio_cast_open { pop } else { pop.ghost() };
                pop.hit(px, py, pw, ph, "auralsle-cast-surface");
                // 无外围阴影与白色描边，纯扁平主题一致卡片
                pop.fill(px, py, pw, ph, 14.0, pop_bg);

                let ast = ast_pop.clone();
                let role_lbl = if lcfg.audio_broadcast_mode == 1 {
                    "📢 广播发出"
                } else if lcfg.audio_broadcast_mode == 2 {
                    "👂 只听主机"
                } else if !lcfg.audio_send_targets.is_empty() && !lcfg.audio_listen_sources.is_empty() {
                    "🔁 双向中"
                } else if !lcfg.audio_send_targets.is_empty() || ast.capturing {
                    "📤 发出中"
                } else if !lcfg.audio_listen_sources.is_empty() || ast.uplink_active {
                    "🎧 接收中"
                } else {
                    "空闲"
                };
                pop.text(px + 12.0, py + 15.0, &crate::locale::tx("音频投送与共享"), 10.6, W::Bold, pop_ink, H::Left);
                let rb_col = if role_lbl == "空闲" { pop_muted } else { pop_accent };
                pop.text(px + 106.0, py + 15.0, role_lbl, 8.8, W::Semibold, rb_col, H::Left);

                // 右上：「混音」+「设备设置 ↗」+ 关闭 ×
                let mix_hit = pop.hit(px + pw - 126.0, py + 5.0, 36.0, 20.0, "cast-mixer-tab").on_hover_cursor(egui::CursorIcon::PointingHand);
                let (mhov, _) = pop.hover_t(&mix_hit);
                let mix_bg = if self.music_cast_mixer_tab {
                    Color32::from_rgba_unmultiplied(pop_accent.r(), pop_accent.g(), pop_accent.b(), 225)
                } else {
                    crate::paint::mix(chip_idle, chip_idle_hov, mhov)
                };
                pop.fill(px + pw - 126.0, py + 5.0, 36.0, 20.0, 7.0, mix_bg);
                pop.centered_text(px + pw - 108.0, py + 15.0, "混音", 8.2, W::Semibold, if self.music_cast_mixer_tab { pop_accent_ink } else { pop_ink }, H::Center);
                if mix_hit.clicked() {
                    self.music_cast_mixer_tab = !self.music_cast_mixer_tab;
                    if self.music_cast_mixer_tab {
                        self.music_cast_mixer_cache = (-10.0, Vec::new());
                    }
                }
                let set_hit = pop.hit(px + pw - 86.0, py + 5.0, 58.0, 20.0, "cast-open-settings").on_hover_cursor(egui::CursorIcon::PointingHand);
                let (shov, _) = pop.hover_t(&set_hit);
                pop.fill(px + pw - 86.0, py + 5.0, 58.0, 20.0, 7.0, crate::paint::mix(chip_idle, chip_idle_hov, shov));
                pop.centered_text(px + pw - 57.0, py + 15.0, "设备设置 ↗", 8.2, W::Semibold, pop_ink, H::Center);
                if set_hit.clicked() {
                    self.music_audio_cast_open = false;
                    self.settings_tab = 20;
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), 3usize));
                    self.open_settings();
                }
                let cls_hit = pop.hit(px + pw - 24.0, py + 5.0, 18.0, 20.0, "cast-close").on_hover_cursor(egui::CursorIcon::PointingHand);
                pop.centered_text(px + pw - 15.0, py + 15.0, "×", 11.5, W::Semibold, pop_muted, H::Center);
                if cls_hit.clicked() {
                    self.music_audio_cast_open = false;
                }

                if self.music_cast_mixer_tab {
                    let mut my = py + 32.0;
                    if mixer_apps.is_empty() {
                        pop.text(px + 14.0, my + 11.0, "当前无活跃音频应用", 8.4, W::Regular, pop_muted, H::Left);
                    } else {
                        for app_s in mixer_apps.iter().take(4) {
                            pop.fill(px + 10.0, my, pw - 20.0, 22.0, 6.0, row_bg);
                            let nm = pop.fit(&app_s.name, 8.2, W::Semibold, 78.0);
                            pop.text(px + 16.0, my + 11.0, &nm, 8.2, W::Semibold, pop_ink, H::Left);
                            let bar_x = px + 98.0;
                            let bar_w = pw - 166.0;
                            let bar_hit = pop.hit(bar_x, my + 2.0, bar_w, 18.0, ("cast-mix-bar", app_s.pid))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let frac = (app_s.volume_pct as f32 / 100.0).clamp(0.0, 1.0);
                            pop.fill(bar_x, my + 9.0, bar_w, 4.0, 2.0, chip_idle);
                            let fill_col = if app_s.muted { pop_muted } else { pop_accent };
                            if frac > 0.01 {
                                pop.fill(bar_x, my + 9.0, bar_w * frac, 4.0, 2.0, fill_col);
                            }
                            if bar_hit.dragged() || bar_hit.clicked() {
                                if let Some(pt) = bar_hit.interact_pointer_pos() {
                                    let bar_r = pop.rect(bar_x, my, bar_w, 22.0);
                                    let pct = (((pt.x - bar_r.left()) / bar_r.width().max(1.0)).clamp(0.0, 1.0) * 100.0).round() as u8;
                                    let _ = crate::lan_share::audio_set_app_volume(app_s.pid, Some(pct), Some(false));
                                    self.music_cast_mixer_cache.0 = -10.0;
                                }
                            }
                            pop.centered_text(px + pw - 50.0, my + 11.0, &format!("{}%", app_s.volume_pct), 7.8, W::Semibold, if app_s.muted { pop_muted } else { pop_ink }, H::Center);
                            let mut_hit = pop.hit(px + pw - 34.0, my + 2.5, 20.0, 17.0, ("cast-mix-mute", app_s.pid))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            pop.fill(px + pw - 34.0, my + 2.5, 20.0, 17.0, 5.0, if app_s.muted { Color32::from_rgba_unmultiplied(244, 63, 94, 180) } else { chip_idle });
                            pop.centered_text(px + pw - 24.0, my + 11.0, if app_s.muted { "🔇" } else { "🔊" }, 8.0, W::Regular, pop_ink, H::Center);
                            if mut_hit.clicked() {
                                let _ = crate::lan_share::audio_set_app_volume(app_s.pid, None, Some(!app_s.muted));
                                self.music_cast_mixer_cache.0 = -10.0;
                            }
                            my += 26.0;
                        }
                    }
                } else {

                // 快捷模式条：广播全部 / 只听主机 / 静音送音
                let my = py + 30.0;
                let bw3 = (pw - 24.0 - 10.0) / 3.0;
                for (mi, (lbl, on, act_id)) in [
                    ("📢 广播全部", lcfg.audio_broadcast_mode == 1, 0u8),
                    ("👂 只听主机", lcfg.audio_broadcast_mode == 2, 1u8),
                    ("静音送音", lcfg.audio_send_muted, 2u8),
                ]
                .into_iter()
                .enumerate()
                {
                    let bx = px + 12.0 + mi as f32 * (bw3 + 5.0);
                    let r_btn = pop.hit(bx, my, bw3, 21.0, ("cast-quick", act_id)).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let (bh, _) = pop.hover_t(&r_btn);
                    let bg_b = if on {
                        Color32::from_rgba_unmultiplied(pop_accent.r(), pop_accent.g(), pop_accent.b(), 225)
                    } else {
                        crate::paint::mix(chip_idle, chip_idle_hov, bh)
                    };
                    pop.fill(bx, my, bw3, 21.0, 7.0, bg_b);
                    pop.centered_text(bx + bw3 * 0.5, my + 10.5, lbl, 8.4, W::Semibold, if on { pop_accent_ink } else { pop_ink }, H::Center);
                    if r_btn.clicked() {
                        match act_id {
                            0 => crate::lan_share::audio_set_broadcast_mode(if lcfg.audio_broadcast_mode == 1 { 0 } else { 1 }),
                            1 => crate::lan_share::audio_set_broadcast_mode(if lcfg.audio_broadcast_mode == 2 { 0 } else { 2 }),
                            _ => crate::lan_share::audio_set_send_muted(!lcfg.audio_send_muted),
                        }
                    }
                }

                // 在线局域网设备快捷双按钮（含已连接手机与在线电脑）
                let mut ry = py + 58.0;
                pop.text(px + 12.0, ry + 5.0, "局域网设备", 8.0, W::Semibold, pop_muted, H::Left);
                ry += 13.0;
                if cast_rows.is_empty() {
                    pop.text(px + 12.0, ry + 8.0, "暂无在线设备 · 可在「设备 → 音频共享」管理", 8.1, W::Regular, pop_muted, H::Left);
                    ry += 20.0;
                } else {
                    let listen_on_bg = Color32::from_rgba_unmultiplied(16, 185, 129, 215);
                    for (rid, rname, is_mob) in cast_rows.iter().take(2) {
                        let sending_to = crate::lan_share::audio_is_sending_to(rid);
                        let listening_from = if *is_mob {
                            ast_pop.uplink_active
                        } else {
                            lcfg.audio_listen_sources.contains(rid)
                        };
                        pop.fill(px + 10.0, ry, pw - 20.0, 20.0, 6.0, row_bg);
                        let fit_n = pop.fit(rname, 8.3, W::Semibold, pw - 134.0);
                        pop.text(px + 16.0, ry + 10.0, &fit_n, 8.3, W::Semibold, pop_ink, H::Left);
                        let send_x = px + pw - 110.0;
                        let s_hit = pop.hit(send_x, ry + 1.5, 46.0, 17.0, ("cast-send", rid)).on_hover_cursor(egui::CursorIcon::PointingHand);
                        pop.fill(send_x, ry + 1.5, 46.0, 17.0, 5.5, if sending_to { Color32::from_rgba_unmultiplied(pop_accent.r(), pop_accent.g(), pop_accent.b(), 225) } else { chip_idle });
                        pop.centered_text(send_x + 23.0, ry + 10.0, "发给它", 7.8, W::Semibold, if sending_to { pop_accent_ink } else { pop_ink }, H::Center);
                        if s_hit.clicked() {
                            crate::lan_share::audio_toggle_send_target(rid);
                        }
                        let lis_x = px + pw - 60.0;
                        let l_hit = pop.hit(lis_x, ry + 1.5, 46.0, 17.0, ("cast-listen", rid)).on_hover_cursor(egui::CursorIcon::PointingHand);
                        pop.fill(lis_x, ry + 1.5, 46.0, 17.0, 5.5, if listening_from { listen_on_bg } else { chip_idle });
                        pop.centered_text(lis_x + 23.0, ry + 10.0, "收听", 7.8, W::Semibold, if listening_from { theme::WHITE } else { pop_ink }, H::Center);
                        if l_hit.clicked() {
                            crate::lan_share::audio_toggle_listen_source(rid);
                        }
                        ry += 23.0;
                    }
                }

                // 本机输出设备快捷行
                if !outs.is_empty() && ry + 30.0 <= py + ph {
                    ry += 3.0;
                    pop.text(px + 12.0, ry + 5.0, "本机输出", 8.0, W::Semibold, pop_muted, H::Left);
                    ry += 13.0;
                    let mut ox = px + 10.0;
                    for d in outs.iter().take(2) {
                        let is_sel = if lcfg.audio_output_device_id.is_empty() { d.is_default } else { lcfg.audio_output_device_id == d.id };
                        let chip_w = (pw - 26.0) * 0.5;
                        let oh = pop.hit(ox, ry, chip_w, 20.0, ("cast-out", &d.id)).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let sel_bg = Color32::from_rgba_unmultiplied(pop_accent.r(), pop_accent.g(), pop_accent.b(), 195);
                        pop.fill(ox, ry, chip_w, 20.0, 6.0, if is_sel { sel_bg } else { chip_idle });
                        let nm = pop.fit(&d.name, 7.8, W::Regular, chip_w - 10.0);
                        pop.centered_text(ox + chip_w * 0.5, ry + 10.0, &nm, 7.8, W::Semibold, if is_sel { pop_accent_ink } else { pop_ink }, H::Center);
                        if oh.clicked() {
                            crate::lan_share::audio_set_output_device(if d.is_default && lcfg.audio_output_device_id == d.id { "" } else { &d.id });
                        }
                        ox += chip_w + 6.0;
                    }
                }
                }
            }
        }
        // 在 Auralsle 音量按钮上方弹出紧凑纵向音量条（跟随主题且无外围白色描边）
        if let Some((_, vol_r)) = geometry.buttons.iter().find(|(id, _)| *id == 16) {
            if vol_r.w > 1.0 && self.music_volume_ui.is_some() {
                let (music_pal, _) = auralsle_music::resolve_palette(
                    &cfg,
                    self.music_artwork.as_ref().map(|(img, _)| img.as_ref()),
                );
                let theme_base = if cfg.auralsle_capsule_dynamic_color {
                    crate::paint::mix(music_pal.background, music_pal.accent, 0.08)
                } else {
                    self.lifecycle_theme_colors().0
                };
                let vpop_bg = Color32::from_rgba_unmultiplied(theme_base.r(), theme_base.g(), theme_base.b(), 252);
                let vpop_luma = 0.299 * vpop_bg.r() as f32 + 0.587 * vpop_bg.g() as f32 + 0.114 * vpop_bg.b() as f32;
                let vpop_light = vpop_luma > 155.0;
                let vpop_ink = if vpop_light { Color32::from_rgb(24, 28, 36) } else { theme::WHITE };
                let vpop_track = if vpop_light { Color32::from_black_alpha(32) } else { Color32::from_white_alpha(36) };
                let vpop_chip = if vpop_light { Color32::from_black_alpha(18) } else { Color32::from_white_alpha(20) };
                let vpop_acc = if cfg.auralsle_capsule_dynamic_color {
                    music_pal.accent
                } else {
                    Color32::from_rgb(152, 229, 194)
                };
                let a = ctx.animate_bool_with_time(
                    egui::Id::new("auralsle-music-vol-open"),
                    self.music_volume_open,
                    0.12,
                );
                let trigger = c.rect(vol_r.x, vol_r.y, vol_r.w, vol_r.h);
                let pw = 42.0;
                let ph = 98.0;
                let px = (vol_r.x + vol_r.w * 0.5 - pw * 0.5).clamp(10.0, w - pw - 10.0);
                let py = (vol_r.y - ph - 6.0).max(8.0);
                let panel_rect = c.rect(px, py, pw, ph);
                if self.music_volume_open
                    && ctx.input(|i| {
                        i.pointer.any_pressed()
                            && i.pointer
                                .interact_pos()
                                .is_some_and(|p| !panel_rect.contains(p) && !trigger.contains(p))
                    })
                {
                    self.music_volume_open = false;
                }
                if a > 0.01 {
                    let (volume, muted) = self.music_volume_ui.unwrap_or((50, false));
                    let popup = c.faded(a);
                    let popup = if self.music_volume_open { popup } else { popup.ghost() };
                    popup.hit(px, py, pw, ph, "auralsle-vol-surface");
                    popup.fill(px, py, pw, ph, 12.0, vpop_bg);
                    let tr_top = py + 24.0;
                    let tr_h = 42.0;
                    let track = popup.hit_drag(px + 6.0, tr_top - 4.0, pw - 12.0, tr_h + 8.0, "auralsle-vol-track");
                    let mut cmd = None;
                    if popup.live && (track.clicked() || track.dragged() || track.is_pointer_button_down_on()) {
                        if let Some(pt) = track.interact_pointer_pos() {
                            let ly = popup.to_local(pt).y;
                            let pct = ((tr_top + tr_h - ly) / tr_h * 100.0).round().clamp(0.0, 100.0) as u32;
                            cmd = Some(Transport::SetVolume(pct));
                        }
                    }
                    let mute_btn = popup.hit(px + 6.0, py + ph - 24.0, pw - 12.0, 18.0, "auralsle-vol-mute");
                    if popup.live && mute_btn.clicked() {
                        cmd = Some(Transport::SetMute(!muted));
                    }
                    if let Some(command) = cmd {
                        self.change_music_volume(command, cmds);
                    }
                    let (v_now, m_now) = self.music_volume_ui.unwrap_or((volume, muted));
                    let ink = if m_now { theme::GRAY } else { vpop_acc };
                    popup.centered_text(px + pw * 0.5, py + 12.0, &format!("{v_now}%"), 10.0, W::Semibold, vpop_ink, H::Center);
                    popup.fill(px + pw * 0.5 - 2.5, tr_top, 5.0, tr_h, 2.5, vpop_track);
                    let head_y = tr_top + tr_h * (1.0 - v_now as f32 / 100.0);
                    if v_now > 0 {
                        popup.fill(px + pw * 0.5 - 2.5, head_y, 5.0, (tr_top + tr_h - head_y).max(3.0), 2.5, ink);
                    }
                    popup.circle(px + pw * 0.5, head_y, if track.dragged() { 5.0 } else { 4.2 }, vpop_ink);
                    popup.fill(px + 6.0, py + ph - 24.0, pw - 12.0, 18.0, 6.0, vpop_chip);
                    popup.centered_text(px + pw * 0.5, py + ph - 15.0, if m_now { "恢复" } else { "静音" }, 9.0, W::Semibold, vpop_ink, H::Center);
                }
            }
        }
    }

    pub(crate) fn music_volume_bounds(&self)->Rect {
        // 顶栏固定时浮条靠在扬声器左侧，给图钉留下完整热区。
        MUSIC_VOLUME_RECT.translate(egui::vec2(-43.0,27.0)*self.hold_slot)
    }

    pub(crate) fn draw_music_volume(&mut self,c:&Card,cmds:&mut Vec<Cmd>){
        let ctx=c.ui.ctx();
        let placed=self.music_volume_bounds();
        let bounds=MUSIC_VOLUME_RECT;
        let panel=c.rect(placed.min.x,placed.min.y,placed.width(),placed.height());
        let trigger=c.rect(354.0,106.0,26.0,24.0);
        if self.music_volume_open && ctx.input(|i|i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p|!panel.contains(p) && !trigger.contains(p))){
            self.music_volume_open=false;
        }
        let a=ctx.animate_bool_with_time(egui::Id::new("music-volume-open"),self.music_volume_open,0.12);
        let Some((volume,muted))=self.music_volume_ui else{return;};
        if a<0.01{return;}
        let popup=c.shifted(placed.min.x-bounds.min.x,placed.min.y-bounds.min.y).faded(a);
        let popup=if self.music_volume_open{popup}else{popup.ghost()};
        // 浮条最后绘制并占据整块命中区域，防止点击穿到后面的翻页按钮。
        popup.hit(bounds.min.x,bounds.min.y,bounds.width(),bounds.height(),"m-volume-surface");
        popup.fill(bounds.min.x,bounds.min.y,bounds.width(),bounds.height(),12.0,Color32::from_gray(36));
        popup.stroke(bounds.min.x,bounds.min.y,bounds.width(),bounds.height(),12.0,1.0,Color32::from_gray(60));
        let track=popup.hit_drag(351.0,27.0,32.0,54.0,"m-volume-track");
        let mut command=None;
        if popup.live && (track.clicked() || track.dragged() || track.is_pointer_button_down_on()) {
            if let Some(pointer)=track.interact_pointer_pos(){
                command=Some(Transport::SetVolume(((75.0-popup.to_local(pointer).y)/43.0*100.0).round().clamp(0.0,100.0) as u32));
            }
        }else if popup.live && panel.contains(ctx.pointer_hover_pos().unwrap_or(Pos2::ZERO)) {
            let delta=ctx.input(|i|i.raw_scroll_delta.y);
            if delta.abs()>0.5{command=Some(Transport::SetVolume((volume as f32+delta/120.0*4.0).round().clamp(0.0,100.0) as u32));}
        }
        let mute=popup.hit(353.0,82.0,28.0,20.0,"m-volume-mute").on_hover_text(crate::locale::tx(if muted{"恢复音乐音量"}else{"静音音乐，保留当前音量"}));
        let (hover,press)=popup.hover_t(&mute);
        if popup.live && mute.clicked(){command=Some(Transport::SetMute(!muted));}
        if let Some(command)=command {self.change_music_volume(command,cmds);}
        let (volume,muted)=self.music_volume_ui.unwrap_or((volume,muted));
        let ink=if muted{theme::GRAY}else{theme::WHITE};
        popup.centered_text(367.0,20.0,&format!("{volume}%"),10.5,W::Semibold,ink,H::Center);
        popup.fill(364.5,32.0,5.0,43.0,2.5,Color32::from_gray(68));
        let head=75.0-43.0*volume as f32/100.0;
        if volume>0 {popup.fill(364.5,head,5.0,(75.0-head).max(2.5),2.5,ink);}
        popup.circle(367.0,head,if track.dragged(){5.5}else{4.5},ink);
        popup.fill(353.0,82.0,28.0,20.0,6.0,paint::mix(theme::BTN,theme::BTN_HOVER,if muted{1.0}else{hover}));
        popup.scaled(367.0,92.0,1.0-0.06*press).centered_text(367.0,92.0,if muted{"恢复"}else{"静音"},9.5,W::Semibold,theme::WHITE,H::Center);
    }

    fn draw_music_lyrics(&mut self,c:&Card) {
        let (cx, cy, cw, ch) = (243.0, 28.0, 136.0, 74.0);
        let tx = 246.0;
        let col_w = 132.0;
        let mid_y = 64.0;
        let row_step = 29.0;
        let col=c.clipped(cx,cy,cw,ch);
        c.seg((cx - 10.0, 32.0),(cx - 10.0, 98.0),1.0,Color32::from_gray(35));
        if let Some(lyrics)=&self.ly.lyrics {
            let lyric_pos = self.lyric_position();
            let current=if lyrics.synced {lyrics.index_at(lyric_pos)}else{Some(0)};
            let target=current.unwrap_or(0);
            let id=egui::Id::new("music-lyrics-scroll");
            if !self.ly.scroll_animation_started {
                c.ui.ctx().animate_value_with_time(id,target as f32,0.0);
                self.ly.scroll_animation_started=true;
            }
            let position=c.ui.ctx().animate_value_with_time(id,target as f32,0.3);
            let first=(position.floor() as usize).saturating_sub(2);
            let (ca, cb) = if !self.media.title.is_empty() {
                self.extract_artwork_colors()
            } else {
                (theme::WHITE, theme::GRAY)
            };
            #[cfg(feature="sdk-js")]
            let (active_ink, inactive_ink) = self.plugins.appearance_lyrics();
            #[cfg(not(feature="sdk-js"))]
            let (active_ink, inactive_ink) = (None::<Color32>, None::<Color32>);
            for (index,line) in lyrics.lines.iter().enumerate().skip(first).take(6) {
                let distance=index as f32-position;
                if distance.abs()>2.2 {continue;}
                let active=current==Some(index);
                let ink=if active {
                    active_ink.unwrap_or(theme::WHITE)
                } else {
                    inactive_ink.unwrap_or(theme::GRAY)
                };
                let row=col.faded((1.0-distance.abs()*0.35).clamp(0.0,1.0));
                let font=row.font(if active {12.0}else{10.0},if active {W::Semibold}else{W::Regular});
                let norm_line = crate::lyrics::normalize_lyric_whitespace(&line.text);
                #[cfg(feature="sdk-js")]
                if let Some(surface)=self.plugins.lyrics_surface(false).filter(|_|active && self.settings.expanded_lyric_style && norm_line.len()<=crate::lyrics_style::STYLED_TEXT_LIMIT) {
                    let width=col_w*c.s;
                    let (mut job,map)=crate::lyrics_style::job(&norm_line,font.clone(),ink,width,
                        |s|row.painter.layout_no_wrap(s.to_owned(),font.clone(),ink).size().x);
                    job.wrap.max_rows=2;
                    job.wrap.break_anywhere=true;
                    let galley=row.painter.layout_job(job);
                    let has_trans = active && line.translation.as_ref().is_some_and(|tr| !tr.trim().is_empty());
                    let extra_y = if has_trans { -5.0 } else { 0.0 };
                    let y=mid_y+distance*row_step+extra_y-galley.size().y/(2.0*c.s);
                    crate::lyrics_style::draw(&row,row.pos(tx,y),galley,&map,line,
                        lyric_pos,lyrics.line_end(index,self.media.duration as f32),surface,ink,
                        self.media.playing,lyrics.synced);
                    continue;
                }
                // 维语等从右往左的歌词：先按阅读顺序分行再逐行转换（#200）。
                let text=crate::rtl_text::display_wrapped(&norm_line,col_w*c.s,|s|row.painter.layout_no_wrap(s.to_owned(),font.clone(),ink).size().x).into_owned();
                let mut job=egui::text::LayoutJob::simple(text,font,ink,col_w*c.s);
                job.wrap.max_rows=if active {2}else{1};
                job.wrap.break_anywhere=true;
                let galley=row.painter.layout_job(job);
                let has_trans = active && line.translation.as_ref().is_some_and(|tr| !tr.trim().is_empty());
                let extra_y = if has_trans { -5.0 } else if distance > 0.4 && lyrics.lines.get(target).is_some_and(|l| l.translation.as_ref().is_some_and(|tr| !tr.trim().is_empty())) { 8.0 } else { 0.0 };
                let y=mid_y+distance*row_step+extra_y-galley.size().y/(2.0*c.s);
                if active {
                    let next_t = Self::next_distinct_lyric_time(&lyrics.lines, index, 3.5, self.media.duration as f32);
                    let k_pos = self.karaoke_position();
                    let wp = if lyrics.synced { line.word_progress(next_t, k_pos) } else { 1.0 };
                    let gh = galley.size().y / c.s;
                    row.karaoke_galley_smooth(
                        row.pos(tx, y),
                        galley,
                        12.0,
                        wp,
                        ink,
                        paint::alpha(ink, 0.55),
                        Some(ca),
                    );
                    if let Some(ref tr) = line.translation {
                        let tr_clean = crate::lyrics::normalize_lyric_whitespace(tr);
                        if !tr_clean.is_empty() {
                            let tr_col = mix(cb, Color32::from_gray(205), 0.55);
                            row.text(tx, y + gh + 10.5, &row.fit(&tr_clean, 8.8, W::Regular, col_w - 2.0), 8.8, W::Regular, tr_col, H::Left);
                        }
                    }
                } else {
                    row.painter.galley(row.pos(tx,y),galley,ink);
                }
            }
            if !lyrics.synced {col.text(tx,cy + 11.0,"文本歌词",8.0,W::Regular,theme::GRAY,H::Left);}
        } else {
            let status=if self.ly.loading {"正在查找歌词…"}else if let Some(error)=&self.ly.error {error.label()}else{"暂无歌词"};
            let galley=col.painter.layout(status.into(),col.font(10.0,W::Regular),theme::GRAY,130.0*c.s);
            col.painter.galley(col.pos(tx,mid_y-galley.size().y/(2.0*c.s)),galley,theme::GRAY);
            if self.ly.error.is_some() {
                col.text(tx,mid_y + 24.0,"点击重试",9.0,W::Regular,theme::GRAY,H::Left);
                if c.hit(cx,cy,cw,ch,"lyrics-retry").on_hover_text(crate::locale::tx("重新查询当前歌曲的歌词")).clicked(){self.ly.key.clear();self.ly.manual_retry=true;}
            }
        }
    }

    // ================= 专注（番茄钟） =================
    pub(crate) fn page_focus(&mut self, c: &Card, _env: &Env) {
        if cfg!(test) {
            if c.hit(90.0, 8.0, 42.0, 21.0, "focus-settings").clicked() {
                self.open_settings_category(2);
            }
            c.text(111.0, 23.0, "设置", 10.5, W::Regular, theme::GRAY, H::Center);
        }
        let c_shifted = c.shifted(0.0, if cfg!(test) { 0.0 } else { 8.0 });
        let c = &c_shifted;
        let (rx, ry, rr) = (79.0, 74.0, 32.0);
        let frac = self.ring_shown.pos.clamp(0.0, 1.0);
        let run = c.ui.ctx().animate_bool_with_time(egui::Id::new("pomo-run"), self.pomo.running, 0.3);
        let resting=self.pomo.phase!=Phase::Focus;
        let (top,bottom)=if resting{(theme::SOFT_GREEN,mix(theme::SOFT_GREEN,Color32::BLACK,0.2))}else{(theme::RED_TOP,theme::RED)};
        // 外圈柔光；计时中缓慢呼吸
        let breathe = 0.5 + 0.5 * ((self.t * 2.2).sin() as f32);
        let glow = 0.30 + 0.25 * run * breathe;
        c.glow(rx, ry, 48.0, paint::alpha(bottom, glow * 0.55));
        c.ring(rx, ry, rr, 7.0, if resting{mix(theme::CARD,top,0.18)}else{Color32::from_rgb(58,22,26)});
        // 渐变进度环随当前阶段配色。
        if frac > 0.001 {
            let steps = (120.0 * frac).ceil().max(2.0) as usize;
            let a0 = -FRAC_PI_2;
            let mut prev = (rx + rr * a0.cos(), ry + rr * a0.sin());
            for i in 1..=steps {
                let a = a0 + TAU * frac * i as f32 / steps as f32;
                let next = (rx + rr * a.cos(), ry + rr * a.sin());
                let t = ((prev.1 + next.1) * 0.5 - (ry - rr)) / (2.0 * rr);
                c.seg(prev, next, 7.0, mix(top, bottom, t));
                prev = next;
            }
            // 圆头
            c.circle(rx, ry - rr, 3.5, top);
            c.circle(prev.0, prev.1, 3.5, mix(top, bottom, (prev.1 - (ry - rr)) / (2.0 * rr)));
        }
        let hand = if self.pomo.running { (self.t as f32 * 1.2) % TAU } else { 0.0 };
        if resting {
            let t=if self.pomo.running && crate::bar_layout::animations_enabled(){self.t as f32}else{0.0};
            crate::focus_bar::tea(&c.scaled(rx,ry,2.2),rx,ry,frac,t);
        }else{paint::stopwatch(c, rx, ry + 0.5, 15.5, hand * run, theme::WHITE);}

        if !cfg!(test) {
            if let Some(qrem) = self.quick_timer_remaining() {
                let qsec = qrem.ceil() as u32;
                let qlbl = format!("⏱ {:02}:{:02}  ×", qsec / 60, qsec % 60);
                let (qr, qc) = capsule(c, 214.0, 14.0, 100.0, 17.0, "quick-timer-cancel", Color32::from_rgba_unmultiplied(245, 158, 11, 48), Color32::from_rgba_unmultiplied(245, 158, 11, 78));
                qc.text(264.0, 25.5, &qlbl, 8.6, W::Semibold, Color32::from_rgb(253, 224, 71), H::Center);
                if qr.clicked() {
                    self.cancel_quick_timer();
                }
            } else {
                for (idx, mins) in [5u32, 10, 15].into_iter().enumerate() {
                    let qx = 198.0 + idx as f32 * 45.0;
                    let (qr, qc) = capsule(c, qx, 14.0, 40.0, 17.0, ("quick-timer-add", mins), Color32::from_white_alpha(12), Color32::from_white_alpha(26));
                    qc.text(qx + 20.0, 25.5, &format!("+{mins}m"), 8.4, W::Semibold, Color32::from_gray(205), H::Center);
                    if qr.clicked() {
                        self.start_quick_timer(mins);
                    }
                }
            }
        }
        let secs = self.pomo.remaining.max(0.0).ceil() as u32;
        c.text(264.0, 61.0, &format!("{:02}:{:02}", secs / 60, secs % 60), size::HERO + 1.0, W::Bold, if resting{theme::SOFT_GREEN}else{theme::WHITE}, H::Center);
        c.text(264.0, 79.0, self.pomo.phase.label(), size::SMALL, W::Regular, theme::GRAY, H::Center);
        if !cfg!(test) {
            if let Some(partner) = crate::lan_share::study_partner_presence() {
                let p_lbl = if partner.focus_remaining_secs > 0 {
                    format!(
                        "{} · {:02}:{:02}",
                        partner.from_name,
                        partner.focus_remaining_secs / 60,
                        partner.focus_remaining_secs % 60
                    )
                } else {
                    format!("{} · {}", partner.from_name, crate::locale::tx("同频中"))
                };
                let pw = 114.0;
                let px = rx - pw * 0.5;
                c.fill(px, 112.0, pw, 17.0, 8.5, Color32::from_rgba_unmultiplied(52, 211, 153, 34));
                c.stroke(px, 112.0, pw, 17.0, 8.5, 0.8, Color32::from_rgba_unmultiplied(52, 211, 153, 120));
                c.centered_text(rx, 120.5, &c.fit(&p_lbl, 8.2, W::Semibold, pw - 10.0), 8.2, W::Semibold, Color32::from_rgb(110, 231, 183), H::Center);
            }
        }

        // 重置：点一下图标转一圈
        let r = c.hit(317.0, 38.0, 24.0, 24.0, "f-reset");
        let (h, p) = c.hover_t(&r);
        let rc = c.scaled(329.0, 50.0, 1.0 - 0.1 * p);
        rc.circle(329.0, 50.0, 11.0, mix(Color32::from_rgb(28, 28, 30), Color32::from_rgb(50, 50, 54), h));
        paint::reset(&rc, 329.0, 50.0, -self.reset_spin.pos, Color32::from_gray(230));
        if r.clicked() {
            self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
            self.pomo.running = false;
            self.reset_spin.target += TAU;
        }
        if !cfg!(test) {
            let fs = c.hit(345.0, 38.0, 24.0, 24.0, "focus-settings");
            let (fsh, fsp) = c.hover_t(&fs);
            let fsc = c.scaled(357.0, 50.0, 1.0 - 0.1 * fsp);
            fsc.circle(357.0, 50.0, 11.0, mix(Color32::from_rgb(28, 28, 30), Color32::from_rgb(50, 50, 54), fsh));
            paint::sliders(&fsc, 357.0, 50.0, Color32::from_gray(230));
            if fs.clicked() {
                self.open_settings_category(2);
            }
        }

        let pomo_active_or_paused = self.pomo.running
            || self.pomo.remaining < self.phase_secs(self.pomo.phase) - 0.5
            || self.quick_timer_remaining().is_some();
        if pomo_active_or_paused {
            let accent = if resting { theme::SOFT_GREEN } else { theme::RED_TOP };
            let (t_resp, t_btn) = capsule(
                c,
                148.0,
                94.0,
                88.0,
                25.0,
                "f-start",
                mix(theme::BTN, accent, 0.24),
                mix(theme::BTN_HOVER, accent, 0.30),
            );
            t_btn.text(
                192.0,
                110.0,
                if self.pomo.running { "暂停" } else { "继续" },
                size::BODY,
                W::Semibold,
                mix(accent, theme::WHITE, 0.5),
                H::Center,
            );
            let t_resp = t_resp.on_hover_text(crate::locale::tx(if self.pomo.running { "暂停计时" } else { "继续计时" }));
            if t_resp.clicked() {
                self.pomo.completion_pending = false;
                if self.pomo.remaining <= 0.0 {
                    self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                }
                self.pomo.running = !self.pomo.running;
            }

            let (s_resp, s_btn) = capsule(
                c,
                244.0,
                94.0,
                64.0,
                25.0,
                "f-stop",
                Color32::from_rgba_unmultiplied(239, 68, 68, 52),
                Color32::from_rgba_unmultiplied(239, 68, 68, 92),
            );
            s_btn.text(276.0, 110.0, "停止", size::BODY, W::Semibold, Color32::from_rgb(252, 165, 165), H::Center);
            if s_resp.on_hover_text(crate::locale::tx("停止并重置专注计时")).clicked() {
                self.pomo.running = false;
                self.pomo.completion_pending = false;
                self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                self.cancel_quick_timer();
                self.say("已停止专注计时");
            }

            let other = if self.pomo.phase == Phase::Focus { Phase::Rest } else { Phase::Focus };
            let other_lbl = if other == Phase::Focus { "专注" } else { "休息" };
            let (p_resp, p_btn) = capsule(c, 316.0, 94.0, 64.0, 25.0, "f-switch-phase", theme::BTN, theme::BTN_HOVER);
            p_btn.text(348.0, 110.0, other_lbl, size::BODY, W::Semibold, theme::WHITE, H::Center);
            if p_resp.clicked() {
                self.set_phase(other);
            }
        } else {
            for (phase,label,x,width,id) in [(Phase::Focus,"专注",148.0,88.0,"f-focus"),(Phase::Rest,"休息",292.0,88.0,"f-rest")] {
                let selected=self.pomo.phase==phase;
                let accent=if phase==Phase::Focus{theme::RED_TOP}else{theme::SOFT_GREEN};
                let background=if selected{mix(theme::BTN,accent,0.22)}else{theme::BTN};
                let (response,button)=capsule(c,x,94.0,width,25.0,id,background,if selected{mix(theme::BTN_HOVER,accent,0.25)}else{theme::BTN_HOVER});
                #[cfg(windows)]
                if self.glass_controls_ready() {
                    let role = if phase == Phase::Focus { crate::material::ControlRole::Focus } else { crate::material::ControlRole::Rest };
                    c.material_control(&response, c.rect(x, 94.0, width, 25.0), 12.5, role);
                }
                button.text(x+width/2.0,110.0,label,size::BODY,W::Semibold,if selected{mix(accent,theme::WHITE,0.5)}else{theme::WHITE},H::Center);
                if response.clicked(){self.set_phase(phase);}
            }
            let (b2, c2) = capsule(c, 246.0, 94.0, 36.0, 25.0, "f-start", theme::RED, Color32::from_rgb(255, 82, 98));
            paint::play_pause(&c2, 264.0, 106.5, 11.0, run, theme::WHITE);
            let b2=b2.on_hover_text(crate::locale::tx(if self.pomo.running{"暂停计时"}else{"开始计时"}));
            if b2.clicked() {
                self.pomo.completion_pending = false;
                if self.pomo.remaining <= 0.0 {
                    self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                }
                self.pomo.running = !self.pomo.running;
            }
        }
    }

    fn set_phase(&mut self, ph: Phase) {
        if self.pomo.phase==ph {return;}
        self.pomo.phase = ph;
        self.pomo.reset_remaining(self.phase_secs(ph));
        self.pomo.running = false;
    }

    // ================= 饮水 =================
    fn next_hint(&self, env: &Env) -> String {
        Self::clock_after(env, self.settings.water_minutes as f64 * 60.0 - (self.t - self.last_reminder))
    }
    /// 从现在起 secs 秒后的时钟读数（HH:MM）。
    fn clock_after(env: &Env, secs: f64) -> String {
        let total = env.hour() as u32 * 60 + env.minute() + secs.max(0.0) as u32 / 60;
        format!("{:02}:{:02}", (total / 60) % 24, total % 60)
    }

    /// 健康页：标题「健康」后接「喝水 | 久坐」分段切换。两种模式是同一套版式——
    /// 大数字、右上开关、状态行、进度条、主按钮 + 设置、右侧进度环都在同一位置，
    /// 只换内容和主色（蓝 / 绿）。设置按钮、分隔线和开关本体不随切换闪动。
    pub(crate) fn page_water(&mut self, c: &Card, env: &Env) {
        let sv = self.sit_view_t.pos.clamp(0.0, 1.0);
        let h_x = if cfg!(test) { 15.0 } else { 40.0 };
        let c_hdr = c.clone();
        self.health_tabs(&c_hdr, h_x, sv, cfg!(test));
        let c_shifted = c.shifted(0.0, if cfg!(test) { 0.0 } else { 8.0 });
        let c = &c_shifted;

        // 共用的开关：Bencho LiqToggle 液态开关 + 铃铛图标，颜色随模式过渡。
        let sit = self.sit_mode;
        let mut remind_on = if sit { self.settings.sit_remind } else { self.water.remind };
        let tip = match (sit, remind_on) {
            (false, true) => "关闭喝水提醒", (false, false) => "打开喝水提醒",
            (true, true) => "关闭久坐提醒", (true, false) => "打开久坐提醒",
        };
        let accent = mix(theme::BLUE, theme::SIT_GREEN, sv);
        if crate::bencho_ui::liq_toggle_card_ex(
            c,
            160.0,
            36.0,
            38.0,
            19.0,
            &mut remind_on,
            Some(accent),
            Some(tip),
            "w-remind",
            |card, ctr, r, ink| {
                let s = (r / 7.5).clamp(0.75, 1.15);
                paint::bell(&card.scaled(ctr.x, ctr.y, s), ctr.x, ctr.y, ink, 0.0);
            },
        ) {
            if sit {
                self.settings.sit_remind = remind_on;
                self.settings.save();
                self.confirm_health_reminder(crate::extras::HealthReminder::Sit);
                self.say(if self.settings.sit_remind { "久坐提醒已打开" } else { "久坐提醒已关闭" });
            } else {
                self.water.remind = remind_on;
                self.water.save();
                self.confirm_health_reminder(crate::extras::HealthReminder::Water);
                self.say(if self.water.remind { "喝水提醒已打开" } else { "喝水提醒已关闭" });
            }
        }

        let has_undo = !sit && self.last_drink.is_some();
        let (set_x, set_w) = if has_undo { (113.0_f32, 52.0_f32) } else { (123.0_f32, 74.0_f32) };
        let (s, sc) = capsule(c, set_x, 98.0, set_w, 25.0, "w-set", theme::BTN, theme::BTN_HOVER);
        let set_fit = sc.fit("设置", size::BODY, W::Regular, (set_w - 22.0).max(24.0));
        let set_tw = sc.text_w(&set_fit, size::BODY, W::Regular);
        let set_group_w = 12.0 + 3.5 + set_tw;
        let set_start = set_x + (set_w - set_group_w) * 0.5;
        paint::sliders(&sc, set_start + 5.5, 110.5, theme::WHITE);
        sc.text(set_start + 15.0, 114.0, &set_fit, size::BODY, W::Regular, theme::WHITE, H::Left);
        if s.clicked() { self.open_settings_category(1); }
        c.fill(208.0, 36.0, 1.0, 86.0, 0.5, Color32::from_rgb(30, 30, 33));

        // 内容原地交叉淡化，不滑动；不可见的一侧不接收点击。
        if sv < 0.99 {
            let wc = c.faded(1.0 - sv);
            self.water_body(&if sit { wc.ghost() } else { wc }, env);
        }
        if sv > 0.01 {
            let sc = c.faded(sv);
            self.sit_body(&if sit { sc } else { sc.ghost() }, env);
        }
    }

    /// 标题「健康提醒」（「提醒」随模式变蓝 / 绿）与紧跟其后的分段切换：水滴 = 喝水，椅子 = 久坐。
    /// 胶囊外框与标题字等高（11..27），读起来像标题的一部分。设置子页的标题也用它。
    pub(crate) fn health_tabs(&mut self, c: &Card, x: f32, sv: f32, show_title: bool) {
        let accent_now = mix(theme::BLUE, theme::SIT_GREEN, sv);
        let (x0, y, w, h) = if show_title {
            let wa = c.text(x, 25.0, "健康", size::TITLE, W::Bold, theme::WHITE, H::Left);
            let wb = c.text(x + wa + 1.5, 25.0, "提醒", size::TITLE, W::Bold, accent_now, H::Left);
            (x + wa + 1.5 + wb + 7.0, 11.0, 22.0, 16.0)
        } else if cfg!(test) {
            let wa = c.text_w("健康", size::TITLE, W::Bold);
            let wb = c.text_w("提醒", size::TITLE, W::Bold);
            (x + wa + 1.5 + wb + 7.0, 11.0, 22.0, 16.0)
        } else {
            // 运行时与右侧视图切换 [◯ | ▮▮▮] 同行齐平（y=32.0，高度 18.0），保持顶栏标题与其它页面字号完全统一
            (218.0, 32.0, 22.0, 18.0)
        };
        c.fill(x0, y, w * 2.0 + 3.0, h, h / 2.0, Color32::from_rgb(30, 30, 33));
        let px = lerp(x0 + 1.5, x0 + 1.5 + w, sv);
        let pill = mix(Color32::from_rgb(22, 62, 108), Color32::from_rgb(26, 84, 54), sv);
        c.fill(px, y + 1.5, w, h - 3.0, (h - 3.0) / 2.0, pill);
        for i in 0..2 {
            let ix = x0 + 1.5 + i as f32 * w;
            let r = c.hit(ix, y - 3.0, w, h + 6.0, ("health-tab", i))
                .on_hover_text(crate::locale::tx(if i == 0 { "喝水提醒" } else { "久坐提醒" }));
            let (hv, _) = c.hover_t(&r);
            let act = if i == 0 { 1.0 - sv } else { sv };
            let accent = if i == 0 { theme::BLUE } else { theme::SIT_GREEN };
            let icon = mix(mix(Color32::from_gray(110), Color32::from_gray(170), hv), mix(accent, theme::WHITE, 0.25), act);
            if i == 0 {
                paint::droplet(c, ix + w / 2.0, y + h / 2.0, if cfg!(test) { 8.5 } else { 9.8 }, icon);
            } else {
                paint::chair(c, ix + w / 2.0, y + h / 2.0, if cfg!(test) { 0.34 } else { 0.39 }, icon);
            }
            if r.clicked() { self.sit_mode = i == 1; }
        }
    }

    fn water_body(&mut self, c: &Card, env: &Env) {
        let pct = self.water.percent();
        let liters = self.water_ml / 1000.0;
        let pending = self.health_pending[crate::extras::HealthReminder::Water as usize];
        if pending {
            c.text(44.0, 59.0, "待喝水", 24.0, W::Bold, theme::BLUE, H::Left);
        } else {
            let ww = c.text(44.0, 61.0, &format!("{liters:.1}"), size::HERO, W::Bold, theme::WHITE, H::Left);
            c.text(44.0 + ww + 5.0, 60.0, &format!("/ {:.1} L", self.water.goal_ml as f32 / 1000.0), 11.0, W::Semibold, theme::GRAY, H::Left);
        }

        // 今天 · 3% · 下次 08:07
        let mut x = 44.0;
        x += c.text(x, 77.0, "今天 · ", size::SMALL, W::Regular, theme::GRAY, H::Left);
        x += c.text(x, 77.0, &format!("{pct:.0}%"), size::SMALL, W::Bold, theme::BLUE, H::Left);
        if pending {
            c.text(x, 77.0, " · 待确认", size::SMALL, W::Regular, theme::BLUE, H::Left);
        } else if self.water.percent()>=100.0 {
            c.text(x,77.0," · 已达标",size::SMALL,W::Regular,theme::GRAY,H::Left);
        } else if self.water.remind && self.lunch_now(env) {
            c.text(x, 77.0, " · 午休中", size::SMALL, W::Regular, theme::GRAY, H::Left);
        } else if self.water.remind && self.water_hours(env.hour() as u32) {
            c.text(x, 77.0, &format!(" · 下次 {}", self.next_hint(env)), size::SMALL, W::Regular, theme::GRAY, H::Left);
        }
        c.fill(44.0, 84.0, 151.0, 3.5, 1.75, Color32::from_rgb(34, 34, 37));
        let f = self.water_ring.pos.clamp(0.0, 1.0);
        if f > 0.0 {
            c.fill(44.0, 84.0, (151.0 * f).max(3.5), 3.5, 1.75, theme::BLUE);
        }

        let dr_w = if self.last_drink.is_some() { 66.0_f32 } else { 76.0_f32 };
        let (d, dc) = capsule(c, 43.0, 98.0, dr_w, 25.0, "w-drink", theme::BLUE_DEEP, Color32::from_rgb(22, 92, 165));
        let dr_fit = dc.fit("喝一口", size::BODY, W::Semibold, dr_w - 20.0);
        let dr_tw = dc.text_w(&dr_fit, size::BODY, W::Semibold);
        let dr_group_w = 10.0 + 3.5 + dr_tw;
        let dr_start = 43.0 + (dr_w - dr_group_w) * 0.5;
        paint::droplet(&dc, dr_start + 4.5, 110.5, 11.0, Color32::from_rgb(120, 200, 255));
        dc.text(dr_start + 13.0, 114.0, &dr_fit, size::BODY, W::Semibold, Color32::from_rgb(220, 236, 255), H::Left);
        if d.clicked() { self.drink_water(); }
        if self.last_drink.is_some() {
            let (u, uc) = capsule(c, 169.0, 98.0, 34.0, 25.0, "water-undo", Color32::from_white_alpha(16), theme::BTN_HOVER);
            uc.centered_text(186.0, 110.5, "撤销", 9.8, W::Semibold, theme::GRAY, H::Center);
            if u.on_hover_text(crate::locale::tx("撤销最近一次饮水记录")).clicked() {
                if let Some((ml,hour))=self.last_drink.take() {
                    self.water.drunk_ml=self.water.drunk_ml.saturating_sub(ml);
                    self.water.hours[hour]=self.water.hours[hour].saturating_sub(ml);
                    self.water.save(); self.say("已撤销这次记录");
                }
            }
        }

        // 右侧：环形 ↔ 柱状图（大尺寸图标分段胶囊，清晰可辨）
        let vt = self.water_view_t.pos;
        let (sw_x, sw_y, sw_w, sw_h) = (334.0_f32, 24.0_f32, 22.0_f32, 18.0_f32);
        c.fill(sw_x, sw_y, sw_w * 2.0 + 3.0, sw_h, sw_h * 0.5, Color32::from_rgb(30, 30, 34));
        let sw_px = lerp(sw_x + 1.5, sw_x + 1.5 + sw_w, vt.clamp(0.0, 1.0));
        c.fill(sw_px, sw_y + 1.5, sw_w, sw_h - 3.0, (sw_h - 3.0) * 0.5, Color32::from_rgb(24, 72, 124));
        let mut sw_clicked = false;
        for i in 0..2 {
            let ix = sw_x + 1.5 + i as f32 * sw_w;
            let hit = c.hit(ix, sw_y - 2.0, sw_w, sw_h + 4.0, ("w-view-tab", i))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hv, _) = c.hover_t(&hit);
            let on = if i == 0 { 1.0 - vt.clamp(0.0, 1.0) } else { vt.clamp(0.0, 1.0) };
            let col = mix(mix(Color32::from_gray(120), Color32::from_gray(185), hv), theme::WHITE, on);
            let cx_i = ix + sw_w * 0.5;
            let cy_i = sw_y + sw_h * 0.5;
            if i == 0 {
                // 圆环进度图标
                c.ring(cx_i, cy_i, 4.3, 1.5, col);
            } else {
                // 柱状图图标（三根高低柱）
                c.fill(cx_i - 4.2, cy_i + 0.5, 2.0, 3.8, 0.8, col);
                c.fill(cx_i - 1.0, cy_i - 3.8, 2.0, 8.1, 0.8, col);
                c.fill(cx_i + 2.2, cy_i - 1.2, 2.0, 5.5, 0.8, col);
            }
            if hit.clicked() {
                self.water_view = i;
                sw_clicked = true;
            }
        }
        let area = c.hit(214.0, 44.0, 166.0, 82.0, "w-view");
        if !sw_clicked && area.clicked() {
            self.water_view = 1 - self.water_view;
        }

        let ring_a = 1.0 - smoothstep(0.0, 0.6, vt);
        if ring_a > 0.0 {
            let k = 1.0 + 0.22 * vt;
            let rc = c.faded(ring_a).scaled(292.0, 78.0, k);
            Self::progress_ring(&rc, 292.0, 78.0, 33.0, 6.0, f, theme::WATER_TRACK, theme::BLUE);
            rc.text(292.0, 86.0, &format!("{pct:.0}"), 26.0, W::Bold, theme::WHITE, H::Center);
            paint::droplet(&rc, 287.0, 97.0, 7.0, theme::CYAN);
            rc.text(292.5, 100.0, "%", 10.5, W::Semibold, Color32::from_gray(217), H::Left);
        }
        let chart_a = smoothstep(0.25, 1.0, vt);
        if chart_a > 0.0 {
            self.water_chart(&c.faded(chart_a), env, vt);
        }
    }

    /// 久坐：与喝水同一版式，但只讲一件事——「还有多久该起来」。
    /// 提醒后保持待处理，确认或起身后才重新计时。
    fn sit_body(&mut self, c: &Card, env: &Env) {
        let on = self.settings.sit_remind;
        let sat = self.sat_minutes();
        let goal = self.settings.sit_minutes.max(1);
        let focusing = self.pomo.running && self.pomo.phase == Phase::Focus;
        let lunch = self.lunch_now(env);
        let in_hours = self.remind_window(env);
        let left = ((self.sit_due() - self.t).max(0.0) / 60.0).ceil() as u32;
        let pending = on && self.health_pending[crate::extras::HealthReminder::Sit as usize];
        let counting = on && !pending && left > 0;
        // 待处理时进度停在满环，确认后从零开始。
        let frac = if on { (1.0 - (self.sit_due() - self.t) / (goal as f64 * 60.0)).clamp(0.0, 1.0) as f32 }
            else { (sat as f32 / goal as f32).clamp(0.0, 1.0) };
        let fill = theme::SIT_GREEN;

        if pending {
            c.text(44.0, 59.0, "待活动", 24.0, W::Bold, fill, H::Left);
        } else if counting {
            let ww = c.text(44.0, 61.0, &left.to_string(), size::HERO, W::Bold, theme::WHITE, H::Left);
            let max_rem_w = (150.0 - (44.0 + ww + 5.0)).max(36.0);
            c.text(44.0 + ww + 5.0, 60.0, &c.fit("分钟后提醒", 11.0, W::Semibold, max_rem_w), 11.0, W::Semibold, theme::GRAY, H::Left);
        } else {
            c.text(44.0, 59.0, if on { "等待提醒" } else { "已关闭" }, 24.0, W::Bold, theme::GRAY, H::Left);
        }

        // 已坐 25 分钟 · 10:45 提醒
        let tail = if pending { "确认提醒或起身后重新计时".to_string() }
            else if !on { "久坐提醒已关闭".to_string() }
            else if lunch { "午休中不提醒".to_string() }
            else if !in_hours { format!("{:02}:00–{:02}:00 外不提醒", self.settings.water_start, self.settings.water_end) }
            else if !counting && focusing { "专注结束后再提醒".to_string() }
            else { format!("{} 提醒", Self::clock_after(env, self.sit_due() - self.t)) };
        let mut x = 44.0;
        if !pending && counting {
            x += c.text(x, 77.0, "已坐 ", size::SMALL, W::Regular, theme::GRAY, H::Left);
            x += c.text(x, 77.0, &format!("{sat} 分钟"), size::SMALL, W::Bold, fill, H::Left);
            x += c.text(x, 77.0, " · ", size::SMALL, W::Regular, theme::GRAY, H::Left);
        }
        c.text(x, 77.0, &tail, size::SMALL, W::Regular, theme::GRAY, H::Left);
        c.fill(44.0, 84.0, 151.0, 3.5, 1.75, Color32::from_rgb(34, 34, 37));
        if frac > 0.0 {
            c.fill(44.0, 84.0, (151.0 * frac).max(3.5), 3.5, 1.75, fill);
        }

        let (b, bc) = capsule(c, 43.0, 98.0, 76.0, 25.0, "sit-stand", Color32::from_rgb(24, 84, 52), Color32::from_rgb(30, 104, 64));
        let st_fit = bc.fit("起身了", size::BODY, W::Semibold, 51.0);
        let st_tw = bc.text_w(&st_fit, size::BODY, W::Semibold);
        let st_group_w = 10.0 + 4.0 + st_tw;
        let st_start = 43.0 + (76.0 - st_group_w) * 0.5;
        paint::chair(&bc, st_start + 4.5, 110.5, 0.36, Color32::from_rgb(150, 230, 180));
        bc.text(st_start + 13.5, 114.0, &st_fit, size::BODY, W::Semibold, Color32::from_rgb(220, 244, 228), H::Left);
        if b.on_hover_text(crate::locale::tx("确认已起身，重新计时")).clicked() { self.stood_up(); }

        // 右侧：与喝水同一个环，环心是椅子。
        Self::progress_ring(c, 292.0, 78.0, 33.0, 6.0, frac, Color32::from_rgb(16, 48, 32), if on { fill } else { Color32::from_gray(90) });
        let (label, ink) = if !on { ("已关", theme::GRAY) }
            else if pending { ("动一动", fill) }
            else { ("坐着", Color32::from_gray(217)) };
        paint::chair(c, 292.0, 76.0, 0.75, if !on { theme::GRAY } else if pending { fill } else { theme::WHITE });
        c.text(292.0, 101.0, label, 10.5, W::Semibold, ink, H::Center);
    }

    /// 底部留缺口的进度环（约 276°），起点有圆头亮点。
    fn progress_ring(c: &Card, cx: f32, cy: f32, r: f32, thick: f32, frac: f32, track: Color32, color: Color32) {
        let start = 132.0f32.to_radians();
        let sweep = 276.0f32.to_radians();
        c.arc(cx, cy, r, start, start + sweep, thick, track);
        c.circle(cx + r * start.cos(), cy + r * start.sin(), thick * 0.5, track);
        c.circle(cx + r * (start + sweep).cos(), cy + r * (start + sweep).sin(), thick * 0.5, track);
        let end = start + sweep * frac;
        if frac > 0.002 {
            c.arc(cx, cy, r, start, end, thick, color);
        }
        c.circle(cx + r * start.cos(), cy + r * start.sin(), thick * 0.55, color);
        if frac > 0.002 {
            c.circle(cx + r * end.cos(), cy + r * end.sin(), thick * 0.5, color);
        }
    }

    /// 今日分小时柱状图：12 根柱，从当前时间往前；柱子依次升起。
    fn water_chart(&self, c: &Card, env: &Env, vt: f32) {
        let hour = env.hour();
        let first = hour.saturating_sub(8).min(12);
        let (x0, bottom, top) = (224.0, 103.0, 52.0);
        let max = self.water.hours.iter().copied().max().unwrap_or(0).max(500) as f32;
        let scale = if max > 500.0 { (max / 250.0).ceil() * 250.0 } else { 500.0 };
        for (i, label) in [(0.0, format!("{}", scale as u32)), (0.5, format!("{}", (scale / 2.0) as u32)), (1.0, "0 ml".to_string())] {
            let y = lerp(top, bottom, i);
            c.text(343.0, y + 3.0, &label, size::TINY, W::Regular, theme::DIM, H::Left);
            if i == 0.5 {
                for k in 0..28 {
                    c.fill(x0 + k as f32 * 4.0, y, 2.0, 0.8, 0.0, Color32::from_gray(48));
                }
            }
        }
        c.fill(x0 - 2.0, bottom + 1.5, 114.0, 0.8, 0.0, Color32::from_gray(48));
        for i in 0..12 {
            let hr = first + i;
            let x = x0 + i as f32 * 9.4;
            // 依次升起：每根晚 18 ms
            let rise = anim::ease_out_cubic(((vt - 0.3 - i as f32 * 0.03) / 0.5).clamp(0.0, 1.0));
            let full = bottom - top;
            c.fill(x, bottom - full * rise, 5.6, full * rise, 2.8, Color32::from_rgb(26, 26, 29));
            let v = self.water.hours.get(hr).copied().unwrap_or(0) as f32;
            if v > 0.0 {
                let hgt = (full * (v / scale)).max(5.6) * rise;
                let col = if hr == hour { theme::BLUE } else { Color32::from_rgb(40, 120, 190) };
                c.fill(x, bottom - hgt, 5.6, hgt, 2.8, col);
            } else if hr == hour {
                c.circle(x + 2.8, bottom - 2.8, 2.8 * rise, theme::BLUE);
            }
            if hr % 3 == 0 {
                c.text(x + 2.8, 117.0, &format!("{hr:02}"), size::TINY, W::Regular, theme::GRAY, H::Center);
            }
        }
    }

    // ================= 置物架 =================
    /// 标题旁的「文件 | 剪贴板」分栏，返回分栏右边缘。
    /// 页面标题处的「置物架 | 剪贴板」分栏，返回分栏右边缘。
    fn shelf_tabs(&mut self, c: &Card, x: f32) -> f32 {
        let labels = ["置物架", "剪贴板"];
        let font = 12.0;
        let widths: Vec<f32> = labels.iter().map(|l| c.text_w(l, font, W::Bold) + 14.0).collect();
        let total = widths.iter().sum::<f32>() + 4.0;
        c.fill(x, 9.5, total, 21.0, 10.5, theme::BTN);
        let mut left = x + 2.0;
        for (i, (label, w)) in labels.iter().zip(&widths).enumerate() {
            let selected = self.shelf_tab == i;
            let r = c.hit(left, 9.5, *w, 21.0, ("shelf-tab", i));
            let (h, _) = c.hover_t(&r);
            if selected {
                c.fill(left, 11.5, *w, 17.0, 8.5, Color32::from_gray(88));
            } else if h > 0.01 {
                c.fill(left, 11.5, *w, 17.0, 8.5, Color32::from_white_alpha((18.0 * h) as u8));
            }
            c.text(left + w / 2.0, 24.3, label, font, W::Bold, if selected { theme::WHITE } else { theme::GRAY }, H::Center);
            if r.clicked() && !selected {
                self.shelf_tab = i;
                self.confirm_clear = None;
                self.clip_confirm_clear = None;
            }
            left += w;
        }
        x + total
    }

    pub(crate) fn page_clipboard_standalone(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        self.page_clipboard(c, env, cmds);
    }

    pub(crate) fn page_shelf(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        let n = self.shelf.items.len();
        let drag = self.drag_a;
        if cfg!(test) {
            // 拖文件进来时回到「文件」分栏。
            if drag > 0.002 { self.shelf_tab = 0; }
            self.shelf_tabs(c, 13.0);
            if self.shelf_tab == 1 {
                self.page_clipboard(c, env, cmds);
                return;
            }
        }
        if cfg!(test) {
            let header = c.shifted(-self.right_header_shift(), 0.0);
            header.text(344.0,23.0,"添加",size::SMALL,W::Regular,theme::GRAY,H::Right);
            if header.hit(311.0,8.0,38.0,22.0,"shelf-add").on_hover_text(crate::locale::tx("从电脑选择文件")).clicked(){cmds.push(Cmd::AddFiles);}
        } else {
            let add_w = (c.text_w("＋ 添加", 8.5, W::Semibold) + 18.0).clamp(56.0, 96.0);
            let add_x = 378.0 - add_w;
            let mut right_bound = add_x - 6.0;
            if n > 0 && drag <= 0.002 {
                right_bound = (316.0 - (c.text_w("清空", size::SMALL, W::Regular) + 16.0)) - 6.0;
            }
            if crate::lan_share::is_running() && !crate::lan_share::config().trusted_peers.is_empty() {
                let shared_on = crate::lan_share::config().shared_shelf_enabled;
                let sw = (c.text_w("双机同步", 8.0, W::Semibold) + 16.0).clamp(54.0, 74.0);
                let sx = right_bound - sw;
                let (sr, sc) = capsule(
                    c,
                    sx,
                    10.0,
                    sw,
                    19.0,
                    "shelf-shared-toggle",
                    if shared_on {
                        Color32::from_rgba_unmultiplied(16, 185, 129, 86)
                    } else {
                        theme::BTN
                    },
                    if shared_on {
                        Color32::from_rgba_unmultiplied(16, 185, 129, 112)
                    } else {
                        theme::BTN_HOVER
                    },
                );
                sc.text(
                    sx + sw * 0.5,
                    23.2,
                    &crate::locale::tx("双机同步"),
                    8.0,
                    W::Semibold,
                    if shared_on { Color32::from_rgb(167, 243, 208) } else { Color32::from_gray(215) },
                    H::Center,
                );
                if sr.on_hover_text(crate::locale::tx("开启后拖入本地置物架的文件自动镜像至在线配对电脑")).clicked() {
                    crate::lan_share::update_config(|lc| lc.shared_shelf_enabled = !lc.shared_shelf_enabled);
                }
                right_bound = sx - 6.0;
            }
            if crate::pin_image::has_click_through_pins() {
                let uw = (c.text_w("解锁钉图", 8.0, W::Semibold) + 16.0).clamp(54.0, 74.0);
                let ux = right_bound - uw;
                let (ur, uc) = capsule(
                    c,
                    ux,
                    10.0,
                    uw,
                    19.0,
                    "shelf-unlock-pins",
                    Color32::from_rgba_unmultiplied(245, 158, 11, 86),
                    Color32::from_rgba_unmultiplied(245, 158, 11, 116),
                );
                uc.text(ux + uw * 0.5, 23.2, &crate::locale::tx("解锁钉图"), 8.0, W::Semibold, Color32::from_rgb(254, 240, 138), H::Center);
                if ur.on_hover_text(crate::locale::tx("解除全部悬浮钉图的鼠标穿透状态")).clicked() {
                    crate::pin_image::unlock_all_click_through();
                    self.say(crate::locale::tx("已解锁全部悬浮钉图穿透"));
                }
                right_bound = ux - 6.0;
            }
            let status_txt = format!("已收纳 {} 个文件 · 支持拖入/拖出", n);
            let max_status_w = (right_bound - 40.0).max(80.0);
            let status_w = (c.text_w(&status_txt, 8.2, W::Semibold) + 20.0).min(max_status_w);
            if status_w >= 82.0 {
                c.fill(38.0, 10.0, status_w, 19.0, 7.0, Color32::from_white_alpha(12));
                c.text(48.0, 23.2, &c.fit(&status_txt, 8.2, W::Semibold, (status_w - 18.0).max(40.0)), 8.2, W::Semibold, Color32::from_gray(195), H::Left);
            }
            let (add_r, add_b) = capsule(c, add_x, 10.0, add_w, 19.0, "shelf-add", theme::BTN, theme::BTN_HOVER);
            add_b.text(add_x + add_w * 0.5, 23.2, &add_b.fit("＋ 添加", 8.5, W::Semibold, add_w - 8.0), 8.5, W::Semibold, theme::WHITE, H::Center);
            if add_r.on_hover_text(crate::locale::tx("从电脑选择文件放入置物架")).clicked() { cmds.push(Cmd::AddFiles); }
        }
        #[cfg(windows)]
        let selecting = n > 0 && drag <= 0.002 && self.shelf_tools_bar(c);
        #[cfg(not(windows))]
        let selecting = false;
        if !selecting && n > 5 && drag <= 0.002 {
            let page_y = if cfg!(test) { 193.0 } else { 218.0 };
            c.text(209.5, page_y, &format!("{}–{} / {n} · 滚轮查看更多文件", self.shelf_first + 1, (self.shelf_first + 5).min(n)), 10.5, W::Regular, theme::DIM, H::Center);
        }

        if !selecting && n > 0 {
            let confirming = self.confirm_clear.is_some();
            let label = if confirming { "确认" } else { "清空" };
            let lw = c.text_w("清空", size::SMALL, W::Regular) + 16.0;
            let base = if confirming { Color32::from_rgb(120, 28, 36) } else { theme::BTN };
            let hover = if confirming { Color32::from_rgb(150, 34, 44) } else { theme::BTN_HOVER };
            // 放入次顶栏「＋ 添加」左侧（不占用下方文件展示框）
            let (x, y) = if cfg!(test) { (379.0 - lw, 177.0) } else { (316.0 - lw, 10.0) };
            let (r, bc) = capsule(&c.faded(1.0 - drag), x, y, lw, if cfg!(test) { 18.0 } else { 19.0 }, "shelf-clear", base, hover);
            let r = if confirming { r.on_hover_text(crate::locale::tx("再点一次清空置物架（文件本身不动）")) } else { r.on_hover_text(crate::locale::tx("清空置物架")) };
            bc.text(x + lw / 2.0, y + 13.0, label, if cfg!(test) { size::SMALL } else { 8.5 }, W::Semibold, theme::WHITE, H::Center);
            if r.clicked() {
                if confirming {
                    self.shelf.clear();
                    self.icons.clear();
                    self.shelf_born.clear();
                    self.shelf_x.clear();
                    self.shelf_first = 0;
                    self.confirm_clear = None;
                    self.say("置物架已清空（文件本身没动）");
                } else {
                    self.confirm_clear = Some(self.t);
                }
            }
        }

        let body = c.faded(lerp(1.0, if cfg!(test) { 0.14 } else { 0.03 }, drag));
        if n == 0 {
            let a = 1.0 - drag;
            if a > 0.0 {
                let ec = body.faded(a);
                if cfg!(test) {
                    ec.dashed(38.0, 34.0, 343.0, 158.0, 13.0, 1.2, Color32::from_gray(70), 0.0);
                    paint::tray(&ec, 209.5, 92.0, 32.0, 0.0, Color32::from_gray(200), Color32::from_gray(80));
                    ec.text(209.5, 130.0, "把文件拖到这儿临时收纳", 13.0, W::Semibold, theme::WHITE, H::Center);
                    ec.text(209.5, 148.0, "只记本机路径，不复制原文件 · 点一下直接打开或拖出到任意软件", size::TINY, W::Regular, theme::GRAY, H::Center);
                } else {
                    // [修复需求 6 图6 `image_3d5358.jpg`]：将置物架区域完整舒展至 y = 34..222 (高 188px)，虚线框、渐变微光底与图标文字垂直居中对齐！
                    ec.fill(36.0, 34.0, 347.0, 188.0, 14.0, Color32::from_white_alpha(8));
                    ec.dashed(36.0, 34.0, 347.0, 188.0, 14.0, 1.25, Color32::from_gray(82), 0.0);
                    paint::tray(&ec, 209.5, 106.0, 36.0, 0.0, Color32::from_gray(215), Color32::from_gray(90));
                    ec.text(209.5, 148.0, "把文件拖到这儿临时收纳", 13.5, W::Bold, theme::WHITE, H::Center);
                    ec.text(209.5, 168.0, "只记本机路径，不复制原文件 · 点击直接打开或拖出到任意软件", 9.6, W::Regular, Color32::from_gray(165), H::Center);
                }
            }
        } else {
            self.shelf_row(&body, cmds);
        }
        if drag > 0.002 {
            self.drag_overlay(&c.faded(drag));
        }
    }

    fn shelf_row(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let n = self.shelf.items.len();
        let slot = 68.0;
        let center = 209.5;
        let visible = n.min(5) as f32;
        let scroll = self.shelf_scroll.pos;
        let row_h_clip = if cfg!(test) { 142.0 } else { 184.0 };
        let row = c.clipped(36.0, 34.0, 347.0, row_h_clip);
        let dt = self.dt;
        let items = self.shelf.items.clone();
        self.icons.retain(&items);
        self.shelf_x.retain(|p, _| items.contains(p));
        for (i, p) in items.iter().enumerate() {
            let target = center + (i as f32 - scroll - (visible - 1.0) / 2.0) * slot;
            let born = self.shelf_born.get(p).copied();
            let s = self.shelf_x.entry(p.clone()).or_insert_with(|| {
                let start = if born.is_some() { target + slot * 0.9 } else { target };
                Spring::new(start, 230.0, 0.9)
            });
            s.target = target;
            s.step(dt);
            let x = s.pos;
            if x < 0.0 || x > 420.0 {
                continue;
            }
            let appear = born.map(|b| smoothstep(0.0, 0.35, (self.t - b) as f32)).unwrap_or(1.0);
            let edge = smoothstep(26.0, 60.0, x) * smoothstep(392.0, 358.0, x);
            let a = appear * edge;
            if a <= 0.01 {
                continue;
            }
            let r = row.hit_drag(x - 32.0, 36.0, 64.0, 128.0, ("shelf", p));
            let show_hint=self.shelf_menu_rect.is_none() && !r.context_menu_opened() && !r.secondary_clicked();
            if show_hint {r.clone().on_hover_text(p.display().to_string());}
            let (h, pr) = row.hover_t(&r);
            let cc = row.faded(a).scaled(x, 96.0, 1.0 - 0.04 * pr);
            cc.fill(x - 31.0, 36.0, 62.0, 126.0, 11.0, Color32::from_white_alpha((10.0 + 18.0 * h) as u8));
            let lift = -2.5 * h + (1.0 - appear) * 8.0;
            self.file_icon_at(&cc, p, x, 68.0 + lift, 42.0);
            let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let name = cc.fit(&name, size::SMALL, W::Semibold, 58.0);
            cc.text(x, 114.0, &name, size::SMALL, W::Semibold, theme::WHITE, H::Center);
            let meta=self.icons.get(c.ui.ctx(),p).map(|preview|preview.metadata).unwrap_or_default();
            cc.text(x, 130.0, &meta, size::TINY, W::Regular, theme::GRAY, H::Center);
            let ext = p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_else(|| "FILE".into());
            cc.text(x, 147.0, &cc.fit(&ext, 8.5, W::Semibold, 52.0), 8.5, W::Semibold, Color32::from_gray(145), H::Center);
            #[cfg(windows)]
            if let Some(selected) = &mut self.shelf_tools.selection {
                if r.clicked() && !selected.remove(p) { selected.insert(p.clone()); }
                if selected.contains(p) {
                    cc.stroke(x - 31.0, 36.0, 62.0, 126.0, 11.0, 1.2, theme::BLUE);
                    cc.circle(x + 22.0, 45.0, 7.5, theme::BLUE);
                    paint::check(&cc, x + 22.0, 45.0, 7.2, 1.0, 1.4, Color32::WHITE);
                } else {
                    cc.ring(x + 22.0, 45.0, 7.0, 1.2, theme::GRAY);
                }
                continue;
            }
            if r.drag_started() && p.exists() {cmds.push(Cmd::DragFile(p.clone()));}
            let remove=row.hit(x+15.0,36.0,17.0,18.0,("shelf-remove",p));
            let remove_card=row.faded(a);
            remove_card.circle(x+23.5,45.0,7.5,Color32::from_rgb(55,40,46));
            paint::close(&remove_card,x+23.5,45.0,2.4,theme::WHITE);
            let delete = remove.clicked();
            if show_hint {remove.on_hover_text(crate::locale::tx("从置物架移除，保留原文件"));}
            let mut lan_send_clicked: Option<Option<String>> = None;
            if !cfg!(test) && h > 0.05 && crate::lan_share::is_running() {
                let lcfg_s = crate::lan_share::config();
                if !lcfg_s.trusted_peers.is_empty() || crate::lan_share::mobile_client_count() > 0 {
                    let send_hit = row.hit(x - 31.0, 36.0, 17.0, 18.0, ("shelf-lan-send", p))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let send_card = row.faded(a);
                    send_card.circle(x - 22.5, 45.0, 7.5, Color32::from_rgba_unmultiplied(16, 185, 129, 210));
                    send_card.centered_text(x - 22.5, 44.5, "↗", 8.6, W::Bold, Color32::WHITE, H::Center);
                    if show_hint { send_hit.clone().on_hover_text(crate::locale::tx("发送到配对设备 / 手机快传")); }
                    if send_hit.clicked() {
                        lan_send_clicked = Some(None);
                    }
                }
            }
            if r.secondary_clicked() {
                let pos = r.interact_pointer_pos().unwrap_or(r.rect.center());
                self.shelf_ctx_menu = Some((p.clone(), pos, false));
            }
            let menu_open = self.shelf_ctx_menu.is_some();
            if !menu_open {
                if let Some(target_opt) = lan_send_clicked {
                    crate::lan_share::send_paths_to_target(&[p.clone()], Some(target_opt));
                }
                else if delete { self.shelf.remove(p); self.icons.remove(p); self.shelf_x.remove(p); self.shelf_born.remove(p); self.shelf_first=self.shelf_first.min(self.shelf.items.len().saturating_sub(5)); }
                else if r.clicked() {
                    if p.exists() {
                        cmds.push(Cmd::Open(p.clone()));
                    } else {
                        self.say("文件已移动或删除，可从置物架移除");
                    }
                }
            }
        }
    }

    /// 置物架自定义主题右键菜单：严格限制在主窗口边界内（零裁切、零白边、零阴影），支持内联切换「发送到配对设备」子视图。
    pub(crate) fn draw_shelf_ctx_menu(&mut self, ui: &egui::Ui, win: Rect, cmds: &mut Vec<Cmd>) {
        let Some((path, anchor, show_targets)) = self.shelf_ctx_menu.clone() else {
            return;
        };
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.shelf_ctx_menu = None;
            return;
        }
        let lan_on = !cfg!(test) && crate::lan_share::is_running();
        let lcfg_m = if lan_on { Some(crate::lan_share::config()) } else { None };
        let has_targets = lcfg_m
            .as_ref()
            .is_some_and(|c| !c.trusted_peers.is_empty() || crate::lan_share::mobile_client_count() > 0);

        enum MenuAct {
            Open,
            Reveal,
            CopyPath,
            OpenTargets,
            Back,
            SendTarget(Option<String>),
            Remove,
        }
        let mut rows: Vec<(String, MenuAct, bool)> = Vec::new();
        if show_targets {
            rows.push(("‹  返回上一级".to_owned(), MenuAct::Back, false));
            rows.push(("📱 手机快传 / 全部设备".to_owned(), MenuAct::SendTarget(None), false));
            if let Some(lc) = lcfg_m.as_ref() {
                for tp in &lc.trusted_peers {
                    let short: String = tp.name.chars().take(16).collect();
                    rows.push((format!("💻 {short}"), MenuAct::SendTarget(Some(tp.id.clone())), false));
                }
            }
        } else {
            rows.push((crate::locale::tx("打开").to_owned(), MenuAct::Open, false));
            rows.push((crate::locale::tx("在文件夹中显示").to_owned(), MenuAct::Reveal, false));
            rows.push((crate::locale::tx("复制完整路径").to_owned(), MenuAct::CopyPath, false));
            if has_targets {
                rows.push((format!("{}  ▸", crate::locale::tx("发送到配对设备")), MenuAct::OpenTargets, false));
            }
            rows.push((crate::locale::tx("从置物架移除").to_owned(), MenuAct::Remove, true));
        }

        let (bg_c, _, hov_c, ink) = self.pet_menu_theme_colors();
        let row_h = 26.0_f32;
        let pad_x = 6.0_f32;
        let pad_y = 6.0_f32;
        let font_id = theme::font(10.0, theme::W::Semibold);
        let max_lbl_w = rows
            .iter()
            .map(|(lbl, _, _)| ui.painter().layout_no_wrap(lbl.clone(), font_id.clone(), ink).size().x)
            .fold(0.0_f32, f32::max);
        let menu_w = (max_lbl_w + pad_x * 2.0 + 24.0).clamp(158.0, (win.width() - 16.0).max(158.0));
        let menu_h = rows.len() as f32 * row_h + pad_y * 2.0;
        let mx = anchor.x.clamp(win.left() + 8.0, (win.right() - menu_w - 8.0).max(win.left() + 8.0));
        let my = anchor.y.clamp(win.top() + 8.0, (win.bottom() - menu_h - 8.0).max(win.top() + 8.0));
        let menu_rect = Rect::from_min_size(Pos2::new(mx, my), egui::Vec2::new(menu_w, menu_h));
        self.shelf_menu_rect = Some(menu_rect);
        self.pet_bubble_glass_rects.push((menu_rect, 12.0));

        // 点击菜单外部收起
        let clicked_elsewhere = ui.input(|i| {
            i.pointer.primary_clicked()
                && !i.pointer.secondary_clicked()
                && i.pointer.interact_pos().is_some_and(|p| !menu_rect.contains(p))
        });
        if clicked_elsewhere {
            self.shelf_ctx_menu = None;
            return;
        }

        let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
        let solid_base = Color32::from_rgba_unmultiplied(bg_c.r(), bg_c.g(), bg_c.b(), bg_c.a().max(242));
        let mut close_after = false;
        let mut chosen: Option<MenuAct> = None;
        egui::Area::new(egui::Id::new("shelf-ctx-menu-area"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu_rect.min)
            .interactable(true)
            .show(ui.ctx(), |menu_ui| {
                menu_ui.set_min_size(menu_rect.size());
                menu_ui.set_max_size(menu_rect.size());
                let p_fg = menu_ui.painter().with_clip_rect(menu_rect.expand(4.0));
                crate::shape::fill_pill(&p_fg, menu_rect, 12.0, solid_base, feather);
                self.paint_card_body_themed(&p_fg, menu_rect, 12.0, feather, 0.72, win, false, false);
                for (i, (lbl, act, is_danger)) in rows.into_iter().enumerate() {
                    let rr = Rect::from_min_size(
                        Pos2::new(mx + pad_x, my + pad_y + i as f32 * row_h),
                        egui::Vec2::new(menu_w - pad_x * 2.0, row_h - 2.0),
                    );
                    let resp = menu_ui
                        .interact(rr, egui::Id::new(("shelf-ctx-row", show_targets, i)), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        let hcol = if is_danger {
                            Color32::from_rgba_unmultiplied(239, 68, 68, 46)
                        } else {
                            hov_c
                        };
                        p_fg.rect_filled(rr, 7.0, hcol);
                    }
                    let tcol = if is_danger {
                        Color32::from_rgb(248, 113, 113)
                    } else {
                        ink
                    };
                    p_fg.text(
                        Pos2::new(rr.left() + 9.0, rr.center().y),
                        egui::Align2::LEFT_CENTER,
                        &lbl,
                        font_id.clone(),
                        tcol,
                    );
                    if resp.clicked() {
                        chosen = Some(act);
                    }
                }
            });
        if let Some(act) = chosen {
            match act {
                MenuAct::Open => {
                    if path.exists() { cmds.push(Cmd::Open(path)); }
                    close_after = true;
                }
                MenuAct::Reveal => {
                    cmds.push(Cmd::Reveal(path));
                    close_after = true;
                }
                MenuAct::CopyPath => {
                    cmds.push(Cmd::Copy(path.display().to_string()));
                    close_after = true;
                }
                MenuAct::OpenTargets => {
                    self.shelf_ctx_menu = Some((path, anchor, true));
                }
                MenuAct::Back => {
                    self.shelf_ctx_menu = Some((path, anchor, false));
                }
                MenuAct::SendTarget(t) => {
                    crate::lan_share::send_paths_to_target(&[path], Some(t));
                    self.say("已发送至配对设备");
                    close_after = true;
                }
                MenuAct::Remove => {
                    self.shelf.remove(&path);
                    self.icons.remove(&path);
                    self.shelf_x.remove(&path);
                    self.shelf_born.remove(&path);
                    self.shelf_first = self.shelf_first.min(self.shelf.items.len().saturating_sub(5));
                    close_after = true;
                }
            }
        }
        if close_after {
            self.shelf_ctx_menu = None;
        }
    }

    // ================= 剪贴板（置物架第二个分栏 · 加长高度 216 适配 6 行长文本） =================
    fn page_clipboard(&mut self, c: &Card, _env: &Env, _cmds: &mut Vec<Cmd>) {
        if !self.settings.clipboard_history {
            c.dashed(38.0, 34.0, 343.0, 158.0, 13.0, 1.2, Color32::from_gray(70), 0.0);
            c.text(209.5, 98.0, "剪贴板记录已关闭", 12.5, W::Semibold, theme::WHITE, H::Center);
            c.text(209.5, 116.0, "开启后，检测到复制动作并将鼠标移到岛上即可自动展开查看", size::TINY, W::Regular, theme::GRAY, H::Center);
            let (r, bc) = capsule(c, 179.5, 128.0, 60.0, 21.0, "clip-enable", theme::BTN, theme::BTN_HOVER);
            bc.centered_text(209.5, 138.5, "开启", size::SMALL, W::Semibold, theme::WHITE, H::Center);
            if r.clicked() { self.settings.clipboard_history = true; self.clipboard.set_enabled(true); self.settings.save(); }
            return;
        }
        self.clipboard.lock().purge_expired();
        static CLIP_SNAP_CACHE: std::sync::OnceLock<std::sync::Mutex<(u64, std::sync::Arc<Vec<crate::clipboard::Clip>>)>> = std::sync::OnceLock::new();
        let cur_ver = self.clipboard.lock().version;
        let items_arc = {
            let mtx = CLIP_SNAP_CACHE.get_or_init(|| std::sync::Mutex::new((u64::MAX, std::sync::Arc::new(Vec::new()))));
            let mut guard = mtx.lock().unwrap();
            if guard.0 != cur_ver {
                guard.0 = cur_ver;
                guard.1 = std::sync::Arc::new(self.clipboard.lock().display_items());
            }
            guard.1.clone()
        };
        let items = items_arc.as_slice();
        if items.iter().any(|it| it.expires_at.is_some()) {
            c.ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if !cfg!(test) {
            if crate::auralsle_ai_status::config::get().clipboard_ui_mode == 0 {
                self.draw_brimdeck_clipboard_ui(c, items);
            } else {
                self.draw_fly_clipboard_message_ui(c, items);
            }
            return;
        }
        let n = items.len();
        let recent = items.iter().filter(|clip| !clip.pinned).count();
        self.clip_first = self.clip_first.min(n.saturating_sub(CLIP_ROWS));

        // 右上：条数与「清空」（只清未固定的）。
        if recent > 0 {
            let confirming = self.clip_confirm_clear.is_some_and(|at| self.t - at < 3.0);
            if !confirming { self.clip_confirm_clear = None; }
            let label = if confirming { "确认" } else { "清空" };
            let lw = c.text_w("清空", size::SMALL, W::Regular) + 16.0;
            let base = if confirming { Color32::from_rgb(120, 28, 36) } else { theme::BTN };
            let hover = if confirming { Color32::from_rgb(150, 34, 44) } else { theme::BTN_HOVER };
            let x = 351.0 - lw;
            let (r, bc) = capsule(c, x, 11.5, lw, 17.0, "clip-clear", base, hover);
            bc.text(x + lw / 2.0, 23.5, label, size::SMALL, W::Regular, theme::WHITE, H::Center);
            let r = r.on_hover_text(crate::locale::tx(if confirming { "再点一次清空未固定的记录" } else { "清空未固定的记录" }));
            if r.clicked() {
                if confirming {
                    self.clipboard.lock().clear_recent();
                    self.clip_first = 0;
                    self.clip_confirm_clear = None;
                    self.say("剪贴板记录已清空（固定的保留）");
                } else {
                    self.clip_confirm_clear = Some(self.t);
                }
            }
        }

        if n == 0 {
            c.dashed(38.0, 34.0, 343.0, 158.0, 13.0, 1.2, Color32::from_gray(70), 0.0);
            paint::clipboard_glyph(c, 209.5, 88.0, 25.0, Color32::from_gray(200), Color32::from_gray(80));
            c.text(209.5, 126.0, "复制的文字会出现在这里", 12.5, W::Semibold, theme::WHITE, H::Center);
            c.text(209.5, 144.0, "检测到复制后将鼠标移入灵动岛，即可自动展开此剪贴板面板", size::TINY, W::Regular, theme::GRAY, H::Center);
            return;
        }

        if !cfg!(test) {
            self.draw_fly_clipboard_message_ui(c, &items);
            return;
        }
        c.fill(38.0, 32.0, 343.0, 162.0, 12.0, theme::CARD);
        // 超过一屏时右侧细滚动条，滚轮查看。
        if n > CLIP_ROWS {
            let (top, track) = (39.0, 148.0);
            let thumb = (track * CLIP_ROWS as f32 / n as f32).max(14.0);
            let y = top + (track - thumb) * self.clip_first as f32 / (n - CLIP_ROWS) as f32;
            c.fill(375.0, top, 2.5, track, 1.25, Color32::from_white_alpha(14));
            c.fill(375.0, y, 2.5, thumb, 1.25, Color32::from_white_alpha(70));
        }
        enum Action { Copy, Top, Pin, Delete, OpenUrl(String) }
        let mut action = None;
        for (row, clip) in items.iter().skip(self.clip_first).take(CLIP_ROWS).enumerate() {
            let y = 46.5 + row as f32 * 25.2;
            let key = clip.text.as_str();
            let widget_key = egui::Id::new(key);
            let show_lan_push = !cfg!(test) && clip.secret_kind.is_none() && crate::lan_share::is_running();
            let url_opt = if clip.secret_kind.is_none() {
                crate::clipboard::extract_first_url(key)
            } else {
                None
            };
            let open_w = 32.0_f32;
            let open_x = if show_lan_push { 218.0_f32 } else { 236.0_f32 };
            let r = c.hit(
                44.0,
                y - 11.0,
                if url_opt.is_some() { (open_x - 46.0).max(120.0) } else { 258.0 },
                22.5,
                ("clip", widget_key),
            );
            let (h, _) = c.hover_t(&r);
            if h > 0.01 {
                c.fill(44.0, y - 11.0, 329.0, 22.5, 7.5, Color32::from_white_alpha((14.0 * h) as u8));
            }
            if clip.pinned {
                paint::pin(c, 54.0, y, 9.0, theme::BLUE);
            } else {
                c.circle(54.0, y, 2.2, Color32::from_gray(110));
            }
            let display_raw = if let Some(sk) = clip.secret_kind {
                let rem = clip.remaining_secret_secs(std::time::Instant::now()).unwrap_or(0);
                format!("{} · {rem}s", crate::clipboard::mask_secret_preview(&clip.text, sk))
            } else {
                crate::clipboard::preview(&clip.text)
            };
            let text_max_w = if url_opt.is_some() {
                (open_x - 64.0 - 6.0).max(80.0)
            } else if clip.secret_kind.is_none() {
                184.0
            } else {
                206.0
            };
            let text = c.fit(&display_raw, size::BODY, W::Regular, text_max_w);
            c.text(64.0, y + 3.8, &text, size::BODY, W::Regular, Color32::from_gray(238), H::Left);
            let mut open_clicked = false;
            if url_opt.is_some() {
                let open_hit = c.hit(open_x, y - 7.5, open_w, 15.0, ("clip-open-url", widget_key))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::locale::tx("在默认浏览器打开链接"));
                let acc = crate::auralsle_ai_status::plugins::active_accent_color();
                let fill_a = if open_hit.hovered() { 240 } else { 205 };
                c.fill(open_x, y - 7.5, open_w, 15.0, 7.5, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), fill_a));
                c.centered_text(open_x + open_w * 0.5, y, "打开", 8.8, W::Bold, Color32::WHITE, H::Center);
                open_clicked = open_hit.clicked();
            }
            c.text(if show_lan_push { 284.0 } else { 302.0 }, y + 3.5, &clip.at, size::TINY, W::Regular, theme::DIM, H::Right);
            let tip: String = if clip.secret_kind.is_some() {
                display_raw.clone()
            } else {
                clip.text.chars().take(240).collect()
            };
            let r = r.on_hover_text(crate::locale::tx(&format!("{tip}{}\n点击复制", if clip.secret_kind.is_none() && clip.text.chars().count() > 240 { "…" } else { "" })));
            let mut push_phone = false;
            if show_lan_push {
                let send_hit = c.hit(287.0, y - 9.0, 18.0, 18.0, ("clip-lan-send", widget_key))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::locale::tx("推送到手机"));
                let send_col = if send_hit.hovered() { Color32::from_rgb(52, 211, 153) } else { theme::GRAY };
                c.centered_text(296.0, y, "↗", 10.0, W::Bold, send_col, H::Center);
                push_phone = send_hit.clicked();
            }
            let topped = clip.top_order.is_some();
            let top = c.hit(307.0, y - 9.0, 18.0, 18.0, ("clip-top", widget_key)).on_hover_text(if topped {
                "取消置顶"
            } else {
                "置顶显示"
            });
            let top_color = if topped || top.hovered() { theme::BLUE } else { theme::GRAY };
            c.seg((311.5, y - 4.5), (320.5, y - 4.5), 1.2, top_color);
            c.seg((316.0, y - 1.5), (316.0, y + 5.0), 1.2, top_color);
            c.seg((316.0, y - 1.5), (312.9, y + 1.5), 1.2, top_color);
            c.seg((316.0, y - 1.5), (319.1, y + 1.5), 1.2, top_color);
            let pin = c.hit(329.0, y - 9.0, 18.0, 18.0, ("clip-pin", widget_key)).on_hover_text(crate::locale::tx(if clip.pinned { "取消固定" } else { "固定（清空时保留）" }));
            paint::pin(c, 338.0, y, 9.0, if clip.pinned || pin.hovered() { theme::BLUE } else { theme::GRAY });
            let delete = c.hit(350.0, y - 9.0, 17.0, 18.0, ("clip-delete", widget_key)).on_hover_text(crate::locale::tx("删除这条记录"));
            paint::close(c, 358.5, y, 2.4, theme::GRAY);
            if open_clicked {
                if let Some(u) = url_opt {
                    action = Some((key, Action::OpenUrl(u)));
                }
            } else if push_phone {
                if crate::clipboard::is_image_clip(key) {
                    if let Some((_, _, path)) = crate::clipboard::parse_image_clip(key) {
                        if let Ok(bytes) = std::fs::read(&path) {
                            crate::lan_share::push_image_clipboard_now(&bytes);
                            self.say("已推送到手机");
                        }
                    }
                } else {
                    crate::lan_share::push_current_clipboard_now(key);
                    if let Some(u) = crate::clipboard::extract_first_url(key) {
                        crate::lan_share::runtime().enqueue_command("open_url", &u, None);
                    }
                }
            }
            else if delete.clicked() { action = Some((key, Action::Delete)); }
            else if pin.clicked() { action = Some((key, Action::Pin)); }
            else if top.clicked() { action = Some((key, Action::Top)); }
            else if r.clicked() { action = Some((key, Action::Copy)); }
        }
        match action {
            Some((_, Action::OpenUrl(u))) => {
                _cmds.push(Cmd::OpenUrl(u));
            }
            Some((key, Action::Copy)) => {
                #[cfg(all(windows, not(test)))]
                self.say(if crate::clipboard::copy_history(key) { "已复制" } else { "复制失败，请重试" });
                #[cfg(any(not(windows), test))]
                _cmds.push(Cmd::Copy(key.to_string()));
            }
            Some((key, Action::Top)) => {
                let topped = self.clipboard.lock().toggle_top(key);
                if let Some(topped) = topped {
                    if topped { self.clip_first = 0; }
                    c.ui.ctx().request_repaint();
                }
            }
            Some((key, Action::Pin)) => {
                let mut history = self.clipboard.lock();
                let limit_reached = history.position(key).is_some_and(|index| !history.toggle_pin(index));
                drop(history);
                if limit_reached { self.say(format!("最多固定 {} 条", crate::clipboard::MAX_PINNED)); }
            }
            Some((key, Action::Delete)) => {
                let mut history = self.clipboard.lock();
                if let Some(index) = history.position(key) { history.remove(index); }
            }
            None => {}
        }
    }

    fn file_icon_at(&mut self, c: &Card, p: &std::path::Path, cx: f32, cy: f32, sz: f32) {
        let tex=self.icons.get(c.ui.ctx(),p).and_then(|preview|preview.image);
        if let Some(tex) = tex {
            let s = tex.size_vec2();
            let k = sz / s.x.max(s.y);
            let r = Rect::from_center_size(c.pos(cx, cy), s * k * c.s);
            c.painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        } else {
            paint::file_glyph(c, paint::file_kind(p), cx, cy, sz);
        }
    }

    /// 拖入遮罩：有在线配对设备或已安装 OPPO 互联时启用左右弹性双舱（左置物架 / 右跨机与互联直传）。
    fn drag_overlay(&self, c: &Card) {
        if !cfg!(test) {
            let oppo_ready = self.oppo_module_enabled();
            let oppo_sub = self.oppo_split_sublabel();
            let targets = crate::app::drop_hub::collect_lan_drop_targets(oppo_ready, &oppo_sub);
            if !targets.is_empty() {
                crate::app::drop_hub::draw_split_drag_overlay(
                    c,
                    self.t,
                    self.cursor_local,
                    self.drag_split_ratio,
                    &targets,
                );
                return;
            }
        }
        let (x, y, w, h) = if cfg!(test) { (38.0, 32.0, 343.0, 162.0) } else { (36.0, 34.0, 347.0, 188.0) };
        c.fill(x, y, w, h, 12.0, Color32::from_black_alpha(110));
        if let Some(p) = self.cursor_local {
            let px = p.x.clamp(x + 20.0, x + w - 20.0);
            let py = p.y.clamp(y + 10.0, y + h - 10.0);
            c.clipped(x, y, w, h).glow(px, py, 90.0, Color32::from_rgba_unmultiplied(120, 170, 255, 34));
        }
        c.dashed(x, y, w, h, 12.0, 1.4, Color32::from_white_alpha(230), self.t as f32 * 14.0);
        let bob = ((self.t * 5.0).sin() as f32 * 0.5 + 0.5) * 3.0;
        paint::tray(c, 209.5, 96.0, 32.0, bob, theme::WHITE, Color32::from_gray(90));
        c.text(209.5, 132.0, "松手放进置物架", 12.5, W::Semibold, theme::WHITE, H::Center);
    }

    // ================= 待办 =================
    pub(crate) fn page_todo(&mut self, c: &Card, env: &Env, _cmds: &mut Vec<Cmd>) {
        if !cfg!(test) {
            self.draw_fly_todo_page(c, env, _cmds);
            return;
        }
        // 今天未完成优先，已完成沉底；不在今天的重复待办变暗显示、不能勾选。
        let (done, total) = self.todos.progress(&env.today);
        let mut order = self.todos.display_order(&env.today);
        let count = order.len();
        if let Some(edited) = self.editing { order.retain(|&i| i != edited); }
        let pop = self.todo_pop.pos.abs().min(0.4);
        let hc = c.scaled(60.0, 50.0, 1.0 + pop * 0.25);
        let w = hc.text(42.0, 61.0, &format!("{done}"), size::HERO, W::Bold, if done > 0 && done == total { theme::GREEN } else { theme::WHITE }, H::Left);
        hc.text(42.0 + w, 61.0, &format!("/{total}"), size::HERO, W::Bold, theme::WHITE, H::Left);
        c.text(42.0, 78.0, "已完成", size::SMALL, W::Regular, theme::GRAY, H::Left);

        let (add, ac) = capsule(c, 41.0, 96.0, 74.0, 26.0, "t-add", theme::BTN, theme::BTN_HOVER);
        paint::plus(&ac, 56.0, 109.0, 6.2, theme::WHITE, Color32::BLACK);
        ac.text(67.0, 112.5, "加一个", size::BODY, W::Regular, theme::WHITE, H::Left);
        let can_edit = !self.todos.items.is_empty() && !self.adding && self.editing.is_none();
        let ec = if can_edit { c.clone() } else { c.faded(0.45) };
        let (edit, edc) = capsule(&ec, 121.0, 96.0, 68.0, 26.0, "t-edit", theme::BTN, if can_edit { theme::BTN_HOVER } else { theme::BTN });
        if self.todo_choosing{paint::close(&edc,135.0,109.0,3.5,theme::WHITE);}else{paint::pencil(&edc,135.0,109.0,11.0,theme::WHITE);}
        edc.text(145.0, 112.5, if self.todo_choosing{"取消"}else{"改一下"}, size::BODY, W::Regular, theme::WHITE, H::Left);

        c.fill(196.0, 31.0, 181.0, 93.0, 12.0, theme::CARD);
        let editing = self.adding || self.editing.is_some();
        if count == 0 && !editing {
            self.todo_first = 0;
            self.todo_scroll_max = 0;
            paint::checklist(c, 286.5, 64.0, 32.0, Color32::from_gray(150), Color32::from_rgb(52, 54, 58));
            c.text(286.5, 99.0, "今天还没有安排", size::SMALL, W::Regular, theme::GRAY, H::Center);
        } else {
            if editing {
                // 输入行（文本框本身由 app::input_field 放置）
                let y = 46.0;
                c.fill(203.0, y - 10.0, 167.0, 20.0, 7.0, Color32::from_rgb(34, 34, 38));
                c.stroke(203.0, y - 10.0, 167.0, 20.0, 7.0, 1.0, paint::alpha(theme::BLUE, 0.7));
                if self.editing.is_some() {
                    paint::pencil(c, 212.0, y, 9.0, theme::BLUE);
                } else {
                    paint::plus(c, 212.0, y, 5.0, theme::BLUE, Color32::BLACK);
                }
            }
            let ctx = c.ui.ctx().clone();
            let cap = if editing { 2 } else { 3 };
            let mut top = if editing { 57.0 } else { 35.0 };
            // 只测末页的候选项就能确定滚动终点，小列表直接复用这些排版。
            let tail_start = order.len().saturating_sub(cap);
            let tail: Vec<_> = order[tail_start..].iter().map(|&i| TodoRowText::new(c, &self.todos.items[i])).collect();
            let overflow = tail_start > 0 || top + tail.iter().map(TodoRowText::height).sum::<f32>() > 123.0;
            let bottom = if overflow || self.todo_choosing { 110.0 } else { 123.0 };
            let mut remaining = bottom - top;
            let fits = tail.iter().rev().take_while(|row| {
                remaining -= row.height();
                remaining >= 0.0
            }).count();
            self.todo_scroll_max = order.len() - fits;
            self.todo_first = self.todo_first.min(self.todo_scroll_max);
            for (index, &i) in order.iter().enumerate().skip(self.todo_first).take(cap) {
                let measured;
                let layout = if index >= tail_start {
                    &tail[index - tail_start]
                } else {
                    measured = TodoRowText::new(c, &self.todos.items[i]);
                    &measured
                };
                let height = layout.height();
                if top + height > bottom { break; }
                let item = self.todos.items[i].clone();
                let today_item = item.scheduled_on(&env.today);
                let y = top + 11.0;
                let r = c.hit(202.0, top + 1.0, 169.0, height - 2.0, ("todo", i, item.text.as_str()));
                let (h, _) = c.hover_t(&r);
                if h > 0.01 {
                    c.fill(202.0, top + 1.0, 169.0, height - 2.0, 7.0, Color32::from_white_alpha((12.0 * h) as u8));
                }
                top += height;
                let checked = item.done_for(&env.today);
                let ct = ctx.animate_bool_with_time(egui::Id::new(("todo-check", item.text.as_str())), checked, 0.28);
                let rc = if today_item { c.clone() } else { c.faded(0.45) };
                if self.todo_choosing{paint::pencil(c,212.0,y,10.0,theme::BLUE);}else{
                    rc.ring(212.0, y, 5.2, 1.3, paint::alpha(Color32::from_gray(120), 1.0 - ct));
                    if ct > 0.0 {
                        c.circle(212.0, y, 6.0 * anim::ease_out_cubic(ct.min(1.0) / 0.6).min(1.0), theme::GREEN);
                        paint::check(c, 212.0, y, 6.0, smoothstep(0.3, 1.0, ct), 1.4, Color32::BLACK);
                    }
                }
                let repeat_hint = if item.is_repeating() { format!("\n{}{}", crate::model::repeat_label(item.repeat), if today_item { "" } else { " · 今天不用做" }) } else { String::new() };
                r.clone().on_hover_text(format!("{}{}{}",item.text,repeat_hint,item.reminder_text().map(|d|format!("\n提醒：{d}")).unwrap_or_default()));
                let tcol = mix(Color32::from_gray(235), Color32::from_gray(110), ct);
                for (line, text) in layout.lines.iter().enumerate() {
                    let line_y = y + line as f32 * 12.0;
                    let tw = rc.text(223.0, line_y + 3.8, text, size::BODY, W::Regular, tcol, H::Left);
                    if line == 0 && !layout.tag.is_empty() {
                        rc.text(223.0 + tw + 5.0, y + 3.2, &layout.tag, size::TINY, W::Regular, if today_item { theme::BLUE } else { theme::GRAY }, H::Left);
                    }
                    if ct > 0.0 {
                        c.fill(223.0, line_y + 0.2, tw * smoothstep(0.2, 1.0, ct), 1.0, 0.5, Color32::from_gray(110));
                    }
                }
                if self.todo_choosing{
                    c.text(366.0,y+3.8,"修改",size::TINY,W::Regular,theme::BLUE,H::Right);
                    if r.clicked(){self.todo_choosing=false;self.editing=Some(i);self.adding=false;self.buf=item.text.clone();self.todo_input_focused=false;break;}
                    continue;
                }
                let delete=c.hit(353.0,y-9.0,17.0,18.0,("todo-delete",i)).on_hover_text(crate::locale::tx("删除待办")).clicked();
                paint::close(c,361.5,y,2.4,theme::GRAY);
                let reminder=c.hit(333.0,y-9.0,18.0,18.0,("todo-reminder",i)).on_hover_text(item.reminder_text().map(|due|format!("提醒：{due} · 点击修改")).unwrap_or_else(||"设置提醒与每周重复（可选）".into()));
                let reminder_clicked=reminder.clicked();
                let ink=if item.due.is_some()||reminder.hovered(){theme::BLUE}else{theme::GRAY};
                c.ring(342.0,y,4.7,1.1,ink);
                c.path(&[(342.0,y-2.5),(342.0,y),(344.3,y+1.0)],1.1,ink);
                if reminder_clicked {self.open_task_reminder(i);}
                let mut edit_this=false;
                r.context_menu(|ui|{
                    if ui.button(crate::locale::tx("编辑与提醒…")).clicked(){edit_this=true;ui.close_menu();}
                    if ui.button(crate::locale::tx("取消提醒")).clicked(){self.todos.items[i].due=None;self.todos.save();ui.close_menu();}
                });
                if edit_this {self.open_task_dialog(i);}
                if delete {
                    self.todos.items.remove(i);
                    if let Some(index)=self.editing.as_mut(){if i<*index{*index-=1;}}
                    self.todos.save();break;
                }
                if r.clicked() && !edit_this && !reminder_clicked && !today_item {
                    self.say(format!("{}的待办，今天不用做", crate::model::repeat_label(item.repeat)));
                } else if r.clicked() && !r.double_clicked() && !edit_this && !reminder_clicked {
                    let now = self.todos.items[i].done_for(&env.today);
                    self.todos.items[i].toggle(&env.today);
                    self.todos.save();
                    if !now {
                        self.todo_pop.vel += 5.0;
                        self.pet.react(crate::extras::PetState::Happy);
                    }
                }
            }
            if self.todo_choosing{
                c.text(370.0,120.0,if self.todo_scroll_max>0{"点选修改 · 滚轮查看"}else{"点击要修改的事项"},size::TINY,W::Regular,theme::GRAY,H::Right);
            }else if overflow {
                c.text(370.0, 120.0, &format!("共 {count} 项 · 滚轮查看"), size::TINY, W::Regular, theme::DIM, H::Right);
            }
        }

        if add.clicked() {
            self.todo_choosing=false;
            self.todo_first=0;
            self.adding = true;
            self.editing = None;
            self.buf.clear();
            self.todo_input_focused=false;
        }
        if edit.clicked() && can_edit {
            if count==1 {
                let i=order[0];
                self.editing = Some(i);
                self.adding = false;
                self.buf = self.todos.items[i].text.clone();
                self.todo_input_focused=false;
            }else{self.todo_choosing=!self.todo_choosing;if self.todo_choosing{self.pending.push(Cmd::Focus);}}
        }
    }

    // ---------------------------------------------------------------
    // 邮件：有验证码大卡时分栏，否则显示紧凑单行列表。
    // ---------------------------------------------------------------
    fn visible_mail_code(&self)->Option<&mail::Item> {
        self.mail.code_item().filter(|item|!self.mail.manage.trash_open && self.settings.mail_code && !self.mail_code_hidden(item))
    }
    pub(crate) fn mail_list_bounds(&self)->Rect {
        let left=if self.visible_mail_code().is_some(){182.0}else{36.0};
        let bot = if cfg!(test) { 178.0 } else { 204.0 };
        Rect::from_min_max(Pos2::new(left,54.0),Pos2::new(380.0,bot))
    }
    pub(crate) fn page_mail(&mut self, c: &Card, _env: &Env, cmds: &mut Vec<Cmd>) {
        if self.runtime_mail_island_active() {
            if !cfg!(test) && self.t - self.notice_last_sync_at > 15.0 {
                self.notice_last_sync_at = self.t;
                cmds.push(Cmd::SyncWindowsNotifications);
            }
            let cur_w = crate::app::PW;
            let left_x = (crate::app::PW - cur_w) * 0.5;
            let right_x = (crate::app::PW + cur_w) * 0.5;
            let cfg_p = crate::auralsle_ai_status::config::get();
            let bottom_tabs = cfg_p.bottom_tabs_active();
            let shortcuts = !bottom_tabs && self.page_shortcuts_enabled();
            let hide_arrows = cfg_p.hide_nav_arrows || (shortcuts && self.settings.hide_page_arrows);
            let side_pad = if hide_arrows { 14.0 } else { 36.0 };
            let panel_left = left_x + side_pad;
            let panel_right = right_x - side_pad;
            let bottom_reserve = if bottom_tabs {
                52.0
            } else if shortcuts {
                46.0
            } else {
                32.0
            };
            let body_bottom = (self.expanded_height() - bottom_reserve).max(165.0);

            if self.notice_filter == 3 {
                self.mail_manage_tick();
                self.draw_notice_filter_bar(c, panel_left, panel_right, body_bottom, cmds);
                let body_top = 38.0_f32;
                if self.mail.accounts.is_empty() {
                    self.draw_mail_empty_wide(c, panel_left, panel_right, body_top, body_bottom);
                    return;
                }
                if let Some((account, uid)) = self.mail.open_uid.clone() {
                    if let Some(item) = self
                        .mail_rows()
                        .iter()
                        .find(|m| m.uid == uid && m.account.eq_ignore_ascii_case(&account))
                        .cloned()
                    {
                        self.mail_detail_wide(c, &item, cmds, panel_left, panel_right, body_top, body_bottom);
                        return;
                    }
                    self.mail.open_uid = None;
                }
                self.draw_brim_mail_center(c, cmds, panel_left, panel_right, body_top, body_bottom);
                return;
            }

            let filtered: Vec<usize> = self
                .notification_log
                .items
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    let kind_ok = match self.notice_filter {
                        1 => r.is_app_source(),
                        2 => r.is_agent(),
                        _ => true,
                    };
                    kind_ok && (!self.notice_unread_only || r.unread)
                })
                .map(|(i, _)| i)
                .collect();
            let today = chrono::Local::now().date_naive();
            let today_cnt = filtered
                .iter()
                .filter(|&&i| {
                    let r = &self.notification_log.items[i];
                    chrono::DateTime::from_timestamp(r.at, 0)
                        .map(|dt| dt.with_timezone(&chrono::Local).date_naive() == today)
                        .unwrap_or(false)
                })
                .count();
            self.draw_notice_filter_bar(c, panel_left, panel_right, today_cnt as f32, cmds);
            self.draw_brim_notification_center(c, cmds, panel_left, panel_right, body_bottom, &filtered);
            return;
        }
        if self.mail.accounts.is_empty() {
            c.text(42.0, 60.0, "还没有邮箱", 13.0, W::Bold, theme::WHITE, H::Left);
            let hint = c.fit("在设置 → 邮箱里添加；授权码只存进系统凭据管理器", 10.5, W::Regular, 344.0);
            c.text(42.0, 77.0, &hint, 10.5, W::Regular, theme::GRAY, H::Left);
            let (go, gc) = capsule(c, 42.0, 88.0, 84.0, 26.0, "mail-setup", theme::BTN, theme::BTN_HOVER);
            #[cfg(windows)]
            if self.glass_controls_ready() {
                c.material_control(&go, c.rect(42.0, 88.0, 84.0, 26.0), 13.0, crate::material::ControlRole::MailSetup);
            }
            gc.text(58.0, 105.0, "去添加", size::BODY, W::Regular, theme::WHITE, H::Left);
            if go.clicked() {
                self.open_mail_settings();
            }
            return;
        }
        if !cfg!(test) {
            let msg_mode = crate::auralsle_ai_status::config::get().msg_island_filter;
            if msg_mode < 10 {
                self.draw_fly_message_island(c, cmds);
                return;
            }
        }

        self.mail_manage_tick();
        // v0.5.5：点开某封邮件 → 整块换成正文摘要，左上「返回」回到列表。
        if let Some((account, uid)) = self.mail.open_uid.clone() {
            match self.mail_rows()
                .iter()
                .find(|m| m.uid == uid && m.account.eq_ignore_ascii_case(&account))
                .cloned()
            {
                Some(item) => {
                    self.mail_detail(c, &item, cmds);
                    return;
                }
                None => self.mail.open_uid = None,
            }
        }
        let code=self.visible_mail_code().cloned();
        if let Some(raw)=&code {
            c.fill(36.0,36.0,140.0,86.0,11.0,theme::CARD);
            let hidden=self.mail_code_hidden(raw);
            let item=self.display_mail(raw);
            let value=item.code.as_deref().unwrap_or("••••••");
            c.text(46.0,51.0,"验证码",10.5,W::Regular,theme::GRAY,H::Left);
            c.text(166.0,51.0,&c.fit(&item.from,10.5,W::Semibold,78.0),10.5,W::Semibold,theme::WHITE,H::Right);
            let code_size=23.0*(120.0/c.text_w(value,23.0,W::Bold)).min(1.0);
            c.text(46.0,75.0,value,code_size,W::Bold,theme::GREEN,H::Left);
            c.text(46.0,91.0,&c.fit(&item.subject,10.5,W::Regular,120.0),10.5,W::Regular,Color32::from_gray(190),H::Left);
            c.text(46.0,108.0,if hidden{"已隐藏 · 点击查看"}else{"点击复制"},10.5,W::Regular,theme::DIM,H::Left);
            c.text(166.0,108.0,item.time.rsplit(' ').next().unwrap_or(&item.time),10.0,W::Regular,theme::GRAY,H::Right);
            c.hit(42.0,38.0,128.0,16.0,"mail-code-source").on_hover_text(crate::locale::tx(&format!("来自：{}\n{}\n收件邮箱：{}\n{}",item.from,item.subject,item.account,item.time)));
            if c.hit(40.0,56.0,132.0,38.0,("mail-code",item.uid)).on_hover_text(crate::locale::tx(&format!("复制 {} 的验证码",item.from))).clicked(){if hidden{self.reveal_mail_code(raw);}else{cmds.push(Cmd::Copy(value.to_string()));self.code_copied(value);}}
        }
        use crate::mail_manage::{Action,Folder};
        let folder=self.mail.manage.folder();let trash=folder==Folder::Trash;
        #[cfg(feature = "sdk-js")]
        let extension = self.plugins.active_mail_view().map(|(id, layout)| (id.to_owned(), layout));
        #[cfg(not(feature = "sdk-js"))]
        let extension: Option<(String, crate::mail_manage_ui::MailView)> = None;
        let list_bounds=self.mail_list_bounds();let list_x=list_bounds.left();let row_w=list_bounds.width()-14.0;
        let compact=code.is_none();let row_h=if compact{21.5}else{34.0};
        let foot_top = if cfg!(test) { 186.0 } else { list_bounds.bottom() + 4.0 };
        let mut selected = None;
        if let Some((id, layout)) = &extension {
            let accounts: Vec<_> = self.mail.accounts.iter().filter(|a| a.enabled).collect();
            let current = self.mail.manage.view_account.as_ref().filter(|(owner, _)| owner == id)
                .and_then(|(_, email)| accounts.iter().position(|a| a.email.eq_ignore_ascii_case(email)))
                .map_or(0, |index| index + 1);
            let mut index = current;
            let (left_x, right_x, center_x, label_w, y) = if cfg!(test) {
                (176.0, 339.0, 267.0, 144.0, 123.0)
            } else {
                (172.0, 294.0, 241.0, 104.0, foot_top - 1.0)
            };
            for (x, label, delta, hint) in [(left_x, "‹", accounts.len(), "上一个邮箱"), (right_x, "›", 1, "下一个邮箱")] {
                c.text(x + 8.0, y + 12.0, label, 12.0, W::Bold, theme::BLUE, H::Center);
                if c.hit(x, y, 16.0, 16.0, ("mail-view-account-step", x as i32))
                    .on_hover_text(hint).clicked()
                {
                    index = (current + delta) % (accounts.len() + 1);
                }
            }
            let address = index.checked_sub(1).map(|i| accounts[i].email.clone());
            let label = address.as_deref().map(|email| layout.aliases.get(&email.to_ascii_lowercase())
                .map_or(email, String::as_str)).unwrap_or("全部邮箱");
            c.text(center_x, y + 12.0, &c.fit(label, 9.0, W::Regular, label_w), 9.0, W::Regular, theme::WHITE, H::Center);
            let tooltip = format!("{}（{}/{}）{}", address.as_deref().unwrap_or("全部邮箱"),
                index + 1, accounts.len() + 1, layout.start_date.map_or(String::new(), |date| format!(" · {} 起", date)));
            c.hit(left_x + 17.0, y, (right_x - left_x - 19.0).max(40.0), 16.0, "mail-view-account-current").on_hover_text(tooltip);
            self.mail.manage.view_account = address.as_ref().map(|email| (id.clone(), email.clone()));
            selected = address;
        } else {
            self.mail.manage.view_account = None;
        }
        let start = extension.as_ref().and_then(|(_, layout)| layout.start_date);
        let in_scope = |item: &mail::Item| selected.as_ref().is_none_or(|email| item.account.eq_ignore_ascii_case(email))
            && start.is_none_or(|date| item.received_unix
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .is_some_and(|received| received.with_timezone(&chrono::Local).date_naive() >= date));
        let show_unread = extension.as_ref().is_none_or(|(_, layout)| layout.show_unread);
        let all_count=self.mail.recent.iter().filter(|m| in_scope(m)).count();
        let unread=self.mail.recent.iter().filter(|m|in_scope(m)&&self.mail_seen(m,Folder::Inbox)==Some(false)).count();
        if trash{
            c.text(list_x+6.0,47.0,&format!("{} {}",if self.settings.mail_sync_operations{"回收站"}else{"本机回收站"},self.mail.manage.trash.iter().filter(|m| in_scope(m)).count()),10.5,W::Semibold,theme::WHITE,H::Left);
            c.text(375.0,47.0,"返回邮件",10.0,W::Regular,theme::BLUE,H::Right);
            if c.hit(322.0,33.0,56.0,19.0,"mail-trash-back").clicked(){self.mail_toggle_trash();return;}
        }else{
            let all_lbl = format!("全部 {all_count}");
            let unread_lbl = if show_unread { format!("未读 {unread}") } else { "未读".into() };
            let min_tab = if compact { 48.0 } else { 44.0 };
            let all_w = (c.text_w(&all_lbl, 10.0, W::Semibold) + 14.0).clamp(min_tab, 78.0);
            let unread_w = (c.text_w(&unread_lbl, 10.0, W::Semibold) + 14.0).clamp(min_tab, 86.0);
            for (x, width, label, selected, id) in [
                (list_x, all_w, all_lbl, !self.mail.manage.unread_only, "mail-all"),
                (list_x + all_w + 4.0, unread_w, unread_lbl, self.mail.manage.unread_only, "mail-unread"),
            ] {
                if selected { c.fill(x, 33.0, width, 19.0, 6.0, theme::BTN); }
                c.text(x + width / 2.0, 47.0, &c.fit(&label, 10.0, W::Semibold, width - 6.0), 10.0, W::Semibold, if selected { theme::WHITE } else { theme::GRAY }, H::Center);
                if c.hit(x, 33.0, width, 19.0, id).on_hover_text(crate::locale::tx("当前加载的最近邮件")).clicked() { self.mail.manage.unread_only = id == "mail-unread"; }
            }
            let tabs_end = list_x + all_w + 4.0 + unread_w;
            let read_all_w = (c.text_w("全部已读", 9.6, W::Regular) + 6.0).clamp(44.0, 76.0);
            if !cfg!(test) {
                let hub_fs = if compact { 8.2 } else { 7.8 };
                let avail_hub = (377.0 - read_all_w - 6.0 - (tabs_end + 4.0)).max(44.0);
                let hub_w = (c.text_w("返回消息岛", hub_fs, W::Semibold) + 14.0).clamp(48.0, avail_hub.min(92.0));
                let hub_x = (377.0 - read_all_w - 6.0 - hub_w).max(tabs_end + 4.0);
                let (sw_r, sw_b) = capsule(c, hub_x, 33.0, hub_w, 19.0, "fly-msg-hub-switch", theme::BTN, theme::BTN_HOVER);
                sw_b.text(hub_x + hub_w * 0.5, 46.2, &sw_b.fit("返回消息岛", hub_fs, W::Semibold, hub_w - 8.0), hub_fs, W::Semibold, Color32::from_rgb(110, 231, 183), H::Center);
                if sw_r.clicked() {
                    crate::auralsle_ai_status::config::update(|cfg| cfg.msg_island_filter = 0);
                    return;
                }
            } else {
                c.text(307.0, 46.0, if self.settings.mail_sync_operations { "同步" } else { "仅本机" }, 8.0, W::Regular, theme::DIM, H::Center);
            }
            let scope_ready = extension.is_none() || (selected.is_some() && start.is_none());
            let ready = scope_ready && self.mail.manage.pending.is_empty() && self.mail.accounts.iter().any(|a| a.enabled
                && selected.as_ref().is_none_or(|email| a.email.eq_ignore_ascii_case(email))
                && self.mail.manage.data.contains_key(&(crate::mail::key(a), Folder::Inbox)) && self.mail.manage.identities.get(&crate::mail::key(a)) == Some(a));
            c.text(377.0, 47.0, &c.fit("全部已读", 9.6, W::Regular, read_all_w), 9.6, W::Regular, if ready { theme::BLUE } else { theme::DIM }, H::Right);
            let hint = if extension.is_some() && start.is_some() { "有日期筛选时不支持批量标记，请逐封操作" }
                else if extension.is_some() && selected.is_none() { "请先选择具体邮箱" }
                else if self.settings.mail_sync_operations { "将当前范围内的未读邮件全部标为已读" }
                else { "仅将灵屿 AuraIsle 当前加载的邮件标为已读，不更改邮箱" };
            if c.hit(377.0 - read_all_w, 33.0, read_all_w + 3.0, 19.0, "mail-read-all").on_hover_text(hint).clicked() && ready {
                self.mail_manage_request(selected.as_deref(),Folder::Inbox,Action::ReadAll);
            }
        }
        // 底部控件跟随列表底边：放进状态提示、同步模式与回收站入口，避免与列表及页面指示条挤在一起。
        let foot_text_y = foot_top + 11.5;
        if !trash{
            if !cfg!(test) {
                c.text(350.0, foot_text_y, if self.settings.mail_sync_operations{"邮箱同步"}else{"仅本机"}, 8.2, W::Regular, theme::DIM, H::Right);
            }
            let hit=c.hit(359.0,foot_top,22.0,17.0,"mail-trash").on_hover_text(crate::locale::tx("回收站"));
            crate::mail_manage_ui::trash_icon(c,370.0,foot_top+8.0,if hit.hovered(){theme::WHITE}else{theme::GRAY});
            if hit.clicked(){self.mail_toggle_trash();return;}
        }
        if !self.mail.manage.message.is_empty(){
            let status_x = if cfg!(test) { 42.0 } else { list_x + 4.0 };
            let status_w = if cfg!(test) { 125.0 } else if extension.is_some() { 120.0 } else { (304.0 - status_x).max(80.0) };
            c.text(status_x,foot_text_y,&c.fit(&self.mail.manage.message,8.0,W::Regular,status_w),8.0,W::Regular,theme::GRAY,H::Left);
            if c.hit(status_x-2.0,foot_top,status_w+4.0,16.0,"mail-manage-status").on_hover_text(crate::locale::tx(&format!("{}\n点击刷新邮件状态",self.mail.manage.message))).clicked(){self.mail_manage_request(None,folder,Action::Load);}
        }
        let cached_mail_rows = self.mail_rows().to_vec();
        let indices:Vec<_>=cached_mail_rows.iter().enumerate().filter(|(_,m)|in_scope(m)&&(trash||!self.mail.manage.unread_only||self.mail_seen(m,folder)==Some(false))).map(|(i,_)|i).collect();
        if indices.is_empty(){
            let message=if !self.mail.manage.pending.is_empty(){"正在同步邮件…"}else if trash{"回收站为空"}else if self.mail.manage.unread_only{"没有未读邮件"}else{"还没有收到邮件"};
            c.text(list_x+6.0,list_bounds.center().y+4.0,message,11.0,W::Regular,theme::GRAY,H::Left);return;
        }
        let mut content=egui::Ui::new(c.ui.ctx().clone(),egui::Id::new(("mail-list",c.live)),
            egui::UiBuilder::new().max_rect(c.rect(list_bounds.left(),list_bounds.top(),list_bounds.width(),list_bounds.height())).layer_id(c.painter.layer_id()).style(c.ui.style().clone()));
        content.set_clip_rect(c.rect(list_bounds.left(),list_bounds.top(),list_bounds.width(),list_bounds.height()).intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());if !c.live{content.disable();}
        content.spacing_mut().item_spacing.y=0.0;content.spacing_mut().scroll.floating=false;content.spacing_mut().scroll.bar_width=4.0*c.s;content.spacing_mut().scroll.bar_inner_margin=4.0*c.s;
        content.visuals_mut().widgets.inactive.bg_fill=Color32::from_gray(80);
        egui::ScrollArea::vertical().id_salt(("mail-list-scroll",trash,self.mail.manage.unread_only)).max_height(list_bounds.height()*c.s).auto_shrink([false,false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible).show_rows(&mut content,row_h*c.s,indices.len(),|ui,range|{
            let rows:Vec<_>=range.map(|i|cached_mail_rows[indices[i]].clone()).collect();
            for raw in rows{
                let item=self.display_mail(&raw);let hidden=self.mail_code_hidden(&raw);let seen=self.mail_seen(&raw,folder);
                let(rect,_)=ui.allocate_exact_size(egui::vec2(row_w*c.s,row_h*c.s),egui::Sense::hover());
                let mut row=Card::new(ui,rect.min,ui.clip_rect());row.s=c.s;row.live=c.live;
                let hit=row.hit(0.0,0.0,row_w,row_h-1.0,("mail-row",item.uid,item.account.as_str()));
                let hovered=ui.ctx().pointer_hover_pos().is_some_and(|p|rect.contains(p)&&ui.clip_rect().contains(p));
                let ready=self.mail_ready(&item.account,folder);let actions=trash||hovered&&ready;
                if hovered{row.fill(0.0,0.0,row_w,row_h-1.0,5.0,Color32::from_gray(29));}
                if seen==Some(false)&&!trash{row.circle(5.0,if compact{10.5}else{8.0},2.1,theme::BLUE);}
                let ink=if seen==Some(true){theme::GRAY}else{theme::WHITE};
                if compact{
                    row.text(12.0,14.0,&row.fit(&item.from,11.0,W::Semibold,57.0),11.0,W::Semibold,ink,H::Left);
                    let subject_w=(row_w-134.0-if hidden{32.0}else{0.0}).max(10.0);
                    let width=row.text(76.0,14.0,&row.fit(&item.subject,10.5,W::Regular,subject_w),10.5,W::Regular,if seen==Some(true){theme::GRAY}else{Color32::from_gray(210)},H::Left);
                    if hidden{row.fill(80.0+width,5.0,29.0,12.0,3.0,theme::BTN);row.text(94.5+width,14.0,"已隐藏",8.0,W::Regular,theme::GRAY,H::Center);}
                }else{
                    row.text(12.0,12.0,&row.fit(&item.from,11.0,W::Semibold,row_w-65.0),11.0,W::Semibold,ink,H::Left);
                    row.text(12.0,27.0,&row.fit(&item.subject,10.0,W::Regular,row_w-20.0),10.0,W::Regular,theme::GRAY,H::Left);
                }
                let cy=if compact{10.5}else{8.5};let mut acted=false;
                if actions{
                    if trash{
                        row.text(row_w-6.0,cy+4.0,"恢复",10.0,W::Regular,if ready{theme::BLUE}else{theme::DIM},H::Right);
                        if row.hit(row_w-40.0,0.0,36.0,20.0,("mail-restore",item.uid,item.account.as_str())).clicked()&&ready{self.mail_manage_request(Some(&item.account),folder,Action::Move{uid:item.uid});acted=true;}
                    }else{
                        row.ring(row_w-34.0,cy,4.7,1.1,theme::GRAY);paint::check(&row,row_w-34.0,cy,6.0,if seen==Some(true){1.0}else{0.0},1.1,theme::GRAY);
                        if row.hit(row_w-44.0,0.0,20.0,20.0,("mail-seen",item.uid,item.account.as_str())).on_hover_text(crate::locale::tx(if seen==Some(true){"标为未读"}else{"标为已读"})).clicked(){self.mail_manage_request(Some(&item.account),folder,Action::Read{uid:item.uid,seen:seen!=Some(true)});acted=true;}
                        let remove=row.hit(row_w-23.0,0.0,21.0,20.0,("mail-delete",item.uid,item.account.as_str())).on_hover_text(crate::locale::tx(if self.settings.mail_sync_operations{"移到邮箱回收站"}else{"移到本机回收站，不更改邮箱"}));
                        crate::mail_manage_ui::trash_icon(&row,row_w-13.0,cy,if remove.hovered(){theme::RED}else{theme::GRAY});
                        if remove.clicked(){self.mail_manage_request(Some(&item.account),folder,Action::Move{uid:item.uid});acted=true;}
                    }
                }else{row.text(row_w-6.0,cy+4.0,item.time.rsplit(' ').next().unwrap_or(&item.time),10.0,W::Regular,theme::GRAY,H::Right);}
                row.seg((6.0,row_h-0.5),(row_w-6.0,row_h-0.5),0.5,Color32::from_gray(40));
                hit.clone().on_hover_text(crate::locale::tx(&format!("{}\n{}\n收件邮箱：{}\n{}",item.from,item.subject,item.account,item.time)));
                if hit.clicked()&&!acted{self.mail_open(&raw);}
            }
        });
    }

    fn draw_notice_filter_bar(
        &mut self,
        c: &Card,
        panel_left: f32,
        panel_right: f32,
        today_cnt: f32,
        cmds: &mut Vec<Cmd>,
    ) {
        let dark = !matches!(self.settings.skin, crate::model::Skin::GlassLight | crate::model::Skin::Cream);
        let primary_ink = if dark { theme::WHITE } else { Color32::from_gray(24) };
        let secondary_ink = if dark { theme::GRAY } else { Color32::from_gray(92) };
        let tab_idle_ink = if dark {
            Color32::from_rgba_unmultiplied(235, 239, 246, 224)
        } else {
            Color32::from_gray(42)
        };
        let active_pill_bg = crate::auralsle_ai_status::plugins::active_accent_color();

        let app_tab = match crate::locale::current() {
            crate::locale::Language::TraditionalChinese => "應用",
            crate::locale::Language::English => "Apps",
            crate::locale::Language::Japanese => "アプリ",
            crate::locale::Language::Korean => "앱",
            crate::locale::Language::Chinese | crate::locale::Language::Auto => "应用",
        };
        let tabs: [(&str, u8); 4] = [("全部", 0), (app_tab, 1), ("Agent", 2), ("邮箱", 3)];
        let gap = 2.0_f32;
        let max_strip_w = (panel_right - panel_left - 28.0).max(150.0);
        let raw_ws: Vec<f32> = tabs
            .iter()
            .map(|(lbl, _)| (c.text_w(lbl, 9.8, W::Bold) + 14.0).clamp(34.0, 66.0))
            .collect();
        let raw_total: f32 = raw_ws.iter().sum::<f32>() + (tabs.len() - 1) as f32 * gap + 6.0;
        let scale = if raw_total > max_strip_w {
            (max_strip_w - (tabs.len() - 1) as f32 * gap - 6.0) / raw_ws.iter().sum::<f32>().max(1.0)
        } else {
            1.0
        };
        let pill_ws: Vec<f32> = raw_ws.iter().map(|w| (w * scale).max(28.0)).collect();
        let strip_w: f32 = pill_ws.iter().sum::<f32>() + (tabs.len() - 1) as f32 * gap + 6.0;
        let strip_x = panel_left;
        let strip_y = 10.0_f32;
        let strip_bg = if dark {
            Color32::from_rgba_unmultiplied(12, 15, 22, 118)
        } else {
            Color32::from_black_alpha(16)
        };
        c.fill(strip_x, strip_y, strip_w, 22.0, 11.0, strip_bg);
        let mut cur_tx = strip_x + 3.0;
        for (i, (label, id)) in tabs.iter().enumerate() {
            let pill_w = pill_ws[i];
            let tx = cur_tx;
            cur_tx += pill_w + gap;
            let ty = strip_y + 2.0;
            let active = self.notice_filter == *id;
            let hit = c
                .hit(tx, ty, pill_w, 18.0, ("notice-top-filter", *id))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (hv, _) = c.hover_t(&hit);
            let keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            if active {
                c.fill(tx, ty, pill_w, 18.0, 9.0, active_pill_bg);
            } else if hv > 0.02 {
                let fill = if dark {
                    Color32::from_white_alpha((hv * 28.0) as u8)
                } else {
                    Color32::from_black_alpha((hv * 18.0) as u8)
                };
                c.fill(tx, ty, pill_w, 18.0, 9.0, fill);
            }
            let text_col = if active { Color32::WHITE } else { tab_idle_ink };
            let tw_style = if active { W::Bold } else { W::Semibold };
            c.centered_text(
                tx + pill_w * 0.5,
                ty + 9.0,
                &c.fit(label, 9.8, tw_style, (pill_w - 6.0).max(16.0)),
                9.8,
                tw_style,
                text_col,
                H::Center,
            );
            let keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((keep_from, keep_to));
            if hit.clicked() {
                self.notice_filter = *id;
                self.notice_selected_idx = Some(0);
                self.notice_menu_open = false;
            }
        }

        if self.notice_filter != 3 {
            let menu_w = 22.0_f32;
            let menu_x = panel_right - menu_w;
            let menu_hit = c
                .hit(menu_x, strip_y + 1.0, menu_w, 20.0, "nc-list-menu")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (mh, _) = c.hover_t(&menu_hit);
            if mh > 0.02 || self.notice_menu_open {
                c.fill(
                    menu_x,
                    strip_y + 1.0,
                    menu_w,
                    20.0,
                    7.0,
                    if dark {
                        Color32::from_white_alpha((16.0 + mh * 18.0) as u8)
                    } else {
                        Color32::from_black_alpha((12.0 + mh * 14.0) as u8)
                    },
                );
            }
            c.centered_text(menu_x + menu_w * 0.5, strip_y + 11.0, "···", 11.5, W::Bold, secondary_ink, H::Center);
            if menu_hit.clicked() {
                self.notice_menu_open = !self.notice_menu_open;
            }

            let read_all_w = 22.0_f32;
            let read_all_x = menu_x - read_all_w - 3.0;
            let read_all_hit = c
                .hit(read_all_x, strip_y + 1.0, read_all_w, 20.0, "nc-list-read-all")
                .on_hover_text(crate::locale::tx("全部标为已读"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (rh, _) = c.hover_t(&read_all_hit);
            if rh > 0.02 {
                c.fill(
                    read_all_x,
                    strip_y + 1.0,
                    read_all_w,
                    20.0,
                    7.0,
                    if dark {
                        Color32::from_white_alpha((rh * 24.0) as u8)
                    } else {
                        Color32::from_black_alpha((rh * 18.0) as u8)
                    },
                );
            }
            c.centered_text(read_all_x + read_all_w * 0.5, strip_y + 11.0, "✓✓", 9.6, W::Semibold, secondary_ink, H::Center);
            if read_all_hit.clicked() {
                self.notification_log.mark_all_read();
                self.say("已全部设为已读");
            }

            let unread_wt = if self.notice_unread_only { W::Bold } else { W::Semibold };
            let unread_w = (c.text_w("未读", 9.2, W::Bold) + 14.0).clamp(34.0, 58.0);
            let unread_x = read_all_x - unread_w - 4.0;
            let unread_hit = c
                .hit(unread_x, strip_y + 1.0, unread_w, 20.0, "nc-list-unread")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (uh, _) = c.hover_t(&unread_hit);
            let keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            c.fill(
                unread_x,
                strip_y + 1.0,
                unread_w,
                20.0,
                10.0,
                if self.notice_unread_only {
                    Color32::from_rgb(56, 152, 255)
                } else if dark {
                    Color32::from_white_alpha((16.0 + uh * 18.0) as u8)
                } else {
                    Color32::from_black_alpha((12.0 + uh * 14.0) as u8)
                },
            );
            c.centered_text(
                unread_x + unread_w * 0.5,
                strip_y + 11.0,
                &c.fit("未读", 9.2, unread_wt, unread_w - 8.0),
                9.2,
                unread_wt,
                if self.notice_unread_only { Color32::WHITE } else { primary_ink },
                H::Center,
            );
            let keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            if self.notice_unread_only {
                self.panel_keep_ranges.push((keep_from, keep_to));
            }
            if unread_hit.clicked() {
                self.notice_unread_only = !self.notice_unread_only;
                self.notice_selected_idx = Some(0);
            }

            let reveal_all_id = egui::Id::new("notice-center-reveal-all");
            let reveal_all_on = c.ui.ctx().data(|d| d.get_temp::<bool>(reveal_all_id)).unwrap_or(false);
            let mut left_edge = unread_x;
            if !self.settings.notification_preview {
                let rev_lbl = if reveal_all_on { "隐藏" } else { "显示" };
                let rev_wt = if reveal_all_on { W::Bold } else { W::Semibold };
                let rev_w = (c.text_w(rev_lbl, 9.2, W::Bold) + 14.0).clamp(34.0, 54.0);
                let rev_x = unread_x - rev_w - 4.0;
                let rev_hit = c
                    .hit(rev_x, strip_y + 1.0, rev_w, 20.0, "nc-list-reveal-all")
                    .on_hover_text(crate::locale::tx(if reveal_all_on { "重新隐藏消息正文" } else { "一键显示全部被隐藏的消息内容" }))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (rh, _) = c.hover_t(&rev_hit);
                let r_keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                c.fill(
                    rev_x,
                    strip_y + 1.0,
                    rev_w,
                    20.0,
                    10.0,
                    if reveal_all_on {
                        Color32::from_rgb(52, 199, 89)
                    } else if dark {
                        Color32::from_white_alpha((16.0 + rh * 18.0) as u8)
                    } else {
                        Color32::from_black_alpha((12.0 + rh * 14.0) as u8)
                    },
                );
                c.centered_text(
                    rev_x + rev_w * 0.5,
                    strip_y + 11.0,
                    &c.fit(rev_lbl, 9.2, rev_wt, rev_w - 8.0),
                    9.2,
                    rev_wt,
                    if reveal_all_on { Color32::WHITE } else { primary_ink },
                    H::Center,
                );
                let r_keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                if reveal_all_on {
                    self.panel_keep_ranges.push((r_keep_from, r_keep_to));
                }
                if rev_hit.clicked() {
                    c.ui.ctx().data_mut(|d| d.insert_temp(reveal_all_id, !reveal_all_on));
                }
                left_edge = rev_x;
            }

            let count_avail = (left_edge - 6.0) - (strip_x + strip_w + 4.0);
            if count_avail >= 24.0 {
                let count_label = if count_avail >= 56.0 {
                    format!("今天 {} 条", today_cnt as usize)
                } else {
                    format!("{}条", today_cnt as usize)
                };
                c.text(
                    left_edge - 6.0,
                    strip_y + 14.5,
                    &c.fit(&count_label, 9.5, W::Regular, count_avail),
                    9.5,
                    W::Regular,
                    secondary_ink,
                    H::Right,
                );
            }
        } else if !self.mail.accounts.is_empty() && self.mail.open_uid.is_none() {
            use crate::mail_manage::{Action, Folder};
            let folder = self.mail.manage.folder();
            let trash = folder == Folder::Trash;

            let refresh_x = panel_right - 22.0;
            let ref_hit = c
                .hit(refresh_x, strip_y + 1.0, 22.0, 20.0, "nc-mail-refresh")
                .on_hover_text(crate::locale::tx("刷新邮件"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (rfh, _) = c.hover_t(&ref_hit);
            if rfh > 0.02 {
                c.fill(
                    refresh_x,
                    strip_y + 1.0,
                    24.0,
                    20.0,
                    7.0,
                    if dark {
                        Color32::from_white_alpha((rfh * 24.0) as u8)
                    } else {
                        Color32::from_black_alpha((rfh * 18.0) as u8)
                    },
                );
            }
            c.centered_text(refresh_x + 12.0, strip_y + 11.0, "↻", 12.0, W::Semibold, secondary_ink, H::Center);
            if ref_hit.clicked() {
                self.mail_manage_request(None, folder, Action::Load);
            }

            let trash_x = refresh_x - 25.0;
            let trash_hit = c
                .hit(trash_x, strip_y + 1.0, 24.0, 20.0, "nc-mail-trash")
                .on_hover_text(crate::locale::tx(if trash { "返回收件箱" } else { "打开回收站" }))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (trh, _) = c.hover_t(&trash_hit);
            if trash || trh > 0.02 {
                let keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                c.fill(
                    trash_x,
                    strip_y + 1.0,
                    24.0,
                    20.0,
                    7.0,
                    if trash {
                        Color32::from_rgba_unmultiplied(239, 68, 68, 54)
                    } else if dark {
                        Color32::from_white_alpha((trh * 24.0) as u8)
                    } else {
                        Color32::from_black_alpha((trh * 18.0) as u8)
                    },
                );
                crate::mail_manage_ui::trash_icon(
                    c,
                    trash_x + 12.0,
                    strip_y + 11.0,
                    if trash { Color32::from_rgb(248, 113, 113) } else { secondary_ink },
                );
                let keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                if trash {
                    self.panel_keep_ranges.push((keep_from, keep_to));
                }
            } else {
                crate::mail_manage_ui::trash_icon(c, trash_x + 12.0, strip_y + 11.0, secondary_ink);
            }
            if trash_hit.clicked() {
                self.mail_toggle_trash();
                return;
            }

            if !trash {
                let all_ready = self.mail.manage.pending.is_empty()
                    && self.mail.accounts.iter().any(|a| {
                        a.enabled
                            && self.mail.manage.data.contains_key(&(crate::mail::key(a), Folder::Inbox))
                            && self.mail.manage.identities.get(&crate::mail::key(a)) == Some(a)
                    });
                let read_all_x = trash_x - 25.0;
                let read_all_hit = c
                    .hit(read_all_x, strip_y + 1.0, 24.0, 20.0, "nc-mail-read-all")
                    .on_hover_text(crate::locale::tx("全部标为已读"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (rah, _) = c.hover_t(&read_all_hit);
                if rah > 0.02 && all_ready {
                    c.fill(
                        read_all_x,
                        strip_y + 1.0,
                        24.0,
                        20.0,
                        7.0,
                        if dark {
                            Color32::from_white_alpha((rah * 24.0) as u8)
                        } else {
                            Color32::from_black_alpha((rah * 18.0) as u8)
                        },
                    );
                }
                c.centered_text(
                    read_all_x + 12.0,
                    strip_y + 11.0,
                    "✓✓",
                    10.0,
                    W::Semibold,
                    if all_ready { secondary_ink } else { theme::DIM },
                    H::Center,
                );
                if read_all_hit.clicked() && all_ready {
                    self.mail_manage_request(None, Folder::Inbox, Action::ReadAll);
                }

                let unread_w = 46.0_f32;
                let unread_cnt = self
                    .mail
                    .recent
                    .iter()
                    .filter(|m| self.mail_seen(m, Folder::Inbox) == Some(false))
                    .count();
                let unread_x = read_all_x - unread_w - 5.0;
                let unread_hit = c
                    .hit(unread_x, strip_y + 1.0, unread_w, 20.0, "nc-mail-unread")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (uh, _) = c.hover_t(&unread_hit);
                let keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                c.fill(
                    unread_x,
                    strip_y + 1.0,
                    unread_w,
                    20.0,
                    10.0,
                    if self.mail.manage.unread_only {
                        Color32::from_rgb(56, 152, 255)
                    } else if dark {
                        Color32::from_white_alpha((16.0 + uh * 18.0) as u8)
                    } else {
                        Color32::from_black_alpha((12.0 + uh * 14.0) as u8)
                    },
                );
                c.centered_text(
                    unread_x + unread_w * 0.5,
                    strip_y + 11.0,
                    &format!("未读 {}", unread_cnt),
                    9.8,
                    if self.mail.manage.unread_only { W::Bold } else { W::Semibold },
                    if self.mail.manage.unread_only { Color32::WHITE } else { primary_ink },
                    H::Center,
                );
                let keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                if self.mail.manage.unread_only {
                    self.panel_keep_ranges.push((keep_from, keep_to));
                }
                if unread_hit.clicked() {
                    self.mail.manage.unread_only = !self.mail.manage.unread_only;
                }
            } else {
                let trash_label = format!(
                    "{} {}",
                    if self.settings.mail_sync_operations { "回收站" } else { "本机回收站" },
                    self.mail.manage.trash.len()
                );
                c.text(trash_x - 8.0, strip_y + 14.5, &trash_label, 10.0, W::Semibold, secondary_ink, H::Right);
            }
        }
        let _ = (cmds, today_cnt);
    }

    fn draw_brim_notification_center(
        &mut self,
        c: &Card,
        cmds: &mut Vec<Cmd>,
        panel_left: f32,
        panel_right: f32,
        body_bottom: f32,
        filtered: &[usize],
    ) {
        let dark = !matches!(self.settings.skin, crate::model::Skin::GlassLight | crate::model::Skin::Cream);
        let notice_pal = crate::theme::IslandSurfacePalette::for_dark(dark);
        let surface_rgb = if dark { [18, 20, 26] } else { [245, 247, 252] };
        let primary_ink = notice_pal.text_primary;
        let secondary_ink = notice_pal.text_secondary;
        let body_top = 38.0_f32;
        let total_w = (panel_right - panel_left).max(280.0);

        let ratio = self.notice_split_ratio.clamp(0.42, 0.56);
        let split_x = panel_left + total_w * ratio;

        let left_w = (split_x - 6.0 - panel_left).max(120.0);
        let card_h = (body_bottom - body_top).max(120.0);
        let left_rect = c.rect(panel_left, body_top, left_w, card_h);

        let sel_vis = self
            .notice_selected_idx
            .unwrap_or(0)
            .min(filtered.len().saturating_sub(1));
        let focus_real = filtered.get(sel_vis).copied();

        let card_keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        let left_bg = if dark {
            notice_pal.card_bg
        } else {
            Color32::from_rgba_unmultiplied(245, 247, 252, 232)
        };
        c.fill(panel_left, body_top, left_w, card_h, 14.0, left_bg);

        if let Some(real_idx) = focus_real {
            let rec_app_id = self.notification_log.items[real_idx].app_id.clone();
            let rec_app_name = self.notification_log.items[real_idx].app_name.clone();
            let rec_title = self.notification_log.items[real_idx].title.clone();
            let rec_body = self.notification_log.items[real_idx].body.clone();
            let rec_at = self.notification_log.items[real_idx].at;
            let rec_is_agent = self.notification_log.items[real_idx].is_agent();
            let rec_accent = self.notification_log.items[real_idx].accent_rgb;

            let accent_rgb = rec_accent
                .or_else(|| crate::icons::dominant_rgb_for(&rec_app_id, &rec_app_name))
                .unwrap_or_else(|| {
                    if rec_is_agent {
                        let harness = rec_app_id.strip_prefix("agent:").unwrap_or("");
                        let hc = crate::agent::ui::harness_color(harness);
                        [hc.r(), hc.g(), hc.b()]
                    } else {
                        [148, 163, 184]
                    }
                });

            crate::notice_glow::paint_notice_glow_rounded(
                &c.painter,
                left_rect,
                14.0 * c.s,
                accent_rgb,
                surface_rgb,
                dark,
            );
            // 无白边卡片设计（直接依靠背景渐变与色块区分层次）
            let card_keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((card_keep_from, card_keep_to));

            let status_label = if sel_vis == 0 { "最新" } else { "已选" };
            let source_label = if rec_is_agent {
                "Agent"
            } else if rec_app_id.starts_with("oppo-mirror:") {
                "OPPO 镜像"
            } else {
                "Windows"
            };
            let pad = 10.0_f32;
            c.text(panel_left + pad, body_top + 15.0, status_label, 9.6, W::Semibold, secondary_ink, H::Left);
            c.text(panel_left + left_w - pad, body_top + 15.0, source_label, 9.4, W::Regular, secondary_ink, H::Right);

            let icon_x = panel_left + pad;
            let icon_y = body_top + 24.0;
            let icon_sz = 30.0_f32;
            draw_notice_badge_icon(c, icon_x, icon_y, icon_sz, &rec_app_id, &rec_app_name, accent_rgb, dark);
            let tx = icon_x + icon_sz + 7.0;
            let tw = (panel_left + left_w - pad - tx).max(48.0);
            let rel_str = format_notice_relative_time(rec_at, false);
            let sub_meta = c.fit(&format!("{rec_app_name} · {rel_str}"), 9.6, W::Regular, tw);
            c.text(tx, icon_y + 10.5, &sub_meta, 9.6, W::Regular, secondary_ink, H::Left);
            let fit_title = c.fit(&rec_title, 12.2, W::Bold, tw);
            c.text(tx, icon_y + 26.5, &fit_title, 12.2, W::Bold, primary_ink, H::Left);

            let bar_cy = body_bottom - 18.0;
            let btn_r = 11.0_f32;
            let body_y = body_top + 64.0;
            let max_body_bottom = (bar_cy - btn_r - 8.0).max(body_y + 18.0);
            let inner_w = (left_w - pad * 2.0).max(56.0);

            let reveal_id = egui::Id::new(("notice-center-reveal", real_idx, rec_at));
            let reveal_all_on = c.ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("notice-center-reveal-all"))).unwrap_or(false);
            let revealed = reveal_all_on || c.ui.ctx().data(|d| d.get_temp::<bool>(reveal_id)).unwrap_or(false);
            if !self.settings.notification_preview && !revealed {
                let pill_w = inner_w.min(140.0);
                let hit = c
                    .hit(panel_left + pad, body_y, pill_w, 22.0, reveal_id)
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (hv, _) = c.hover_t(&hit);
                c.fill(
                    panel_left + pad,
                    body_y,
                    pill_w,
                    22.0,
                    7.0,
                    if dark {
                        Color32::from_white_alpha((16.0 + hv * 18.0) as u8)
                    } else {
                        Color32::from_black_alpha((12.0 + hv * 14.0) as u8)
                    },
                );
                c.centered_text(
                    panel_left + pad + 8.0,
                    body_y + 11.0,
                    &c.fit("正文已隐藏 · 点击查看", 9.8, W::Regular, pill_w - 14.0),
                    9.8,
                    W::Regular,
                    secondary_ink,
                    H::Left,
                );
                if hit.clicked() {
                    c.ui.ctx().data_mut(|d| d.insert_temp(reveal_id, true));
                }
            } else {
                let display_text = if rec_body.trim().is_empty() {
                    rec_title.as_str()
                } else {
                    rec_body.as_str()
                };
                let body_col = if dark { Color32::from_gray(224) } else { Color32::from_gray(44) };
                let max_lines = (((max_body_bottom - body_y) / 15.0).floor() as usize).clamp(1, 5);
                let lines = c.wrap(display_text, 10.4, W::Regular, inner_w, max_lines);
                for (li, line) in lines.iter().enumerate() {
                    c.text(
                        panel_left + pad,
                        body_y + 11.0 + li as f32 * 15.0,
                        line,
                        10.4,
                        W::Regular,
                        body_col,
                        H::Left,
                    );
                }
            }

            let btns_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            let btn_bg = if dark {
                Color32::from_rgba_unmultiplied(16, 20, 30, 160)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 212)
            };
            let btn_hv_bg = if dark {
                Color32::from_rgba_unmultiplied(30, 38, 54, 212)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 245)
            };
            let btn_ring = if dark {
                Color32::from_white_alpha(64)
            } else {
                Color32::from_black_alpha(32)
            };
            let btn_icon_ink = if dark { Color32::WHITE } else { Color32::from_gray(22) };

            let open_r = 12.0_f32;
            let open_cx = panel_left + left_w - pad - open_r;
            let del_cx = panel_left + pad + btn_r;
            let btn_step = ((open_cx - open_r - btn_r - 6.0 - del_cx) / 2.0).clamp(24.0, 29.0);
            let del_hit = c
                .hit(del_cx - btn_r, bar_cy - btn_r, btn_r * 2.0, btn_r * 2.0, "nc-btn-del")
                .on_hover_text(crate::locale::tx("删除此条通知"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (dh, _) = c.hover_t(&del_hit);
            c.circle(del_cx, bar_cy, btn_r, paint::mix(btn_bg, btn_hv_bg, dh));
            c.ring(del_cx, bar_cy, btn_r, 0.85, btn_ring);
            paint::trash_can(c, del_cx, bar_cy, 9.5, btn_icon_ink);
            if del_hit.clicked() && real_idx < self.notification_log.items.len() {
                self.notification_log.items.remove(real_idx);
                self.notification_log.save();
                self.notice_selected_idx = Some(0);
            }

            let cal_cx = del_cx + btn_step;
            let cal_hit = c
                .hit(cal_cx - btn_r, bar_cy - btn_r, btn_r * 2.0, btn_r * 2.0, "nc-btn-cal")
                .on_hover_text(crate::locale::tx("添加到日程"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (ch, _) = c.hover_t(&cal_hit);
            c.circle(cal_cx, bar_cy, btn_r, paint::mix(btn_bg, btn_hv_bg, ch));
            c.ring(cal_cx, bar_cy, btn_r, 0.85, btn_ring);
            draw_mini_calendar_plus_icon(c, cal_cx, bar_cy, btn_icon_ink);
            if cal_hit.clicked() {
                self.open_calendar(None);
                self.open_calendar_editor(None);
                if let Some(draft) = self.calendar.draft.as_mut() {
                    draft.title = if rec_body.trim().is_empty() || rec_title == rec_app_name {
                        rec_title.clone()
                    } else {
                        format!("{rec_title} · {}", rec_body.lines().next().unwrap_or(""))
                    }
                    .chars()
                    .take(80)
                    .collect();
                    draft.focused = true;
                }
            }

            let todo_cx = cal_cx + btn_step;
            let todo_hit = c
                .hit(todo_cx - btn_r, bar_cy - btn_r, btn_r * 2.0, btn_r * 2.0, "nc-btn-todo")
                .on_hover_text(crate::locale::tx("添加到待办"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (th, _) = c.hover_t(&todo_hit);
            c.circle(todo_cx, bar_cy, btn_r, paint::mix(btn_bg, btn_hv_bg, th));
            c.ring(todo_cx, bar_cy, btn_r, 0.85, btn_ring);
            draw_mini_todo_plus_icon(c, todo_cx, bar_cy, btn_icon_ink);
            if todo_hit.clicked() {
                let todo_text: String = if rec_body.trim().is_empty() {
                    format!("{rec_app_name} · {rec_title}")
                } else {
                    format!("{rec_title}：{}", rec_body.replace('\n', " "))
                }
                .chars()
                .take(80)
                .collect();
                if !todo_text.trim().is_empty() {
                    self.todos.items.insert(0, crate::model::TodoItem::new(todo_text));
                    self.todos.save();
                    self.say("已添加到待办");
                }
            }
            let open_hit = c
                .hit(open_cx - open_r, bar_cy - open_r, open_r * 2.0, open_r * 2.0, "nc-btn-open")
                .on_hover_text(crate::locale::tx("打开来源应用"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (oh, _) = c.hover_t(&open_hit);
            let open_bg = if dark {
                paint::mix(Color32::from_gray(236), Color32::WHITE, oh)
            } else {
                paint::mix(Color32::from_gray(36), Color32::BLACK, oh)
            };
            let open_fg = if dark { Color32::from_gray(20) } else { Color32::WHITE };
            c.circle(open_cx, bar_cy, open_r, open_bg);
            draw_mini_open_arrow_icon(c, open_cx, bar_cy, open_fg);
            let btns_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((btns_from, btns_to));
            if open_hit.clicked() {
                cmds.push(Cmd::OpenNotificationApp {
                    app_id: rec_app_id,
                    app_name: rec_app_name,
                });
            }
        } else {
            c.stroke(
                panel_left,
                body_top,
                left_w,
                card_h,
                14.0,
                0.8,
                if dark {
                    Color32::from_white_alpha(20)
                } else {
                    Color32::from_black_alpha(18)
                },
            );
            let card_keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((card_keep_from, card_keep_to));

            c.centered_text(
                panel_left + left_w * 0.5,
                body_top + card_h * 0.44,
                "暂无通知",
                13.0,
                W::Semibold,
                secondary_ink,
                H::Center,
            );
            c.centered_text(
                panel_left + left_w * 0.5,
                body_top + card_h * 0.44 + 22.0,
                "点击右上 ··· 可发送测试通知",
                10.5,
                W::Regular,
                secondary_ink,
                H::Center,
            );
        }

        c.seg(
            (split_x, body_top + 6.0),
            (split_x, body_bottom - 6.0),
            1.0,
            notice_pal.divider,
        );
        if c.live {
            let drag_rect = c.rect(split_x - 3.5, body_top + 4.0, 7.0, card_h - 8.0);
            let drag = c
                .ui
                .interact(
                    drag_rect,
                    egui::Id::new("notice-center-split-drag"),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if drag.dragged() {
                if let Some(pos) = c.ui.ctx().pointer_interact_pos() {
                    let lx = (pos.x - c.origin.x) / c.s;
                    self.notice_split_ratio = ((lx - panel_left) / total_w).clamp(0.42, 0.56);
                }
            }
        }

        let list_left = split_x + 6.0;
        let list_w = (panel_right - list_left).max(120.0);
        let scroll_top = body_top + 2.0;
        let scroll_rect = c.rect(list_left, scroll_top, list_w, (body_bottom - scroll_top).max(48.0));
        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("brim-notice-scroll-ui", c.live)),
            egui::UiBuilder::new()
                .max_rect(scroll_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.set_clip_rect(scroll_rect.intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        let mut clicked_vis: Option<(usize, usize)> = None;
        let reveal_all_on = c.ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("notice-center-reveal-all"))).unwrap_or(false);
        let show_preview = self.settings.notification_preview || reveal_all_on;
        egui::ScrollArea::vertical()
            .id_salt("brim-notice-list")
            .max_height((body_bottom - scroll_top).max(48.0) * c.s)
            .auto_shrink([false, false])
            .show(&mut content, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for (vis_idx, &real_idx) in filtered.iter().enumerate() {
                    let rec = &self.notification_log.items[real_idx];
                    let row_w = ui.available_width().max(60.0);
                    let (row_rect, row_resp) =
                        ui.allocate_exact_size(egui::vec2(row_w, 38.0), egui::Sense::click());
                    let row_resp = row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let is_sel = focus_real == Some(real_idx);
                    let row_fill = if is_sel {
                        notice_pal.card_bg_alt
                    } else if row_resp.hovered() {
                        notice_pal.card_hover
                    } else {
                        Color32::TRANSPARENT
                    };
                    if row_fill != Color32::TRANSPARENT {
                        ui.painter().rect_filled(row_rect, 9.0, row_fill);
                    }

                    let ir = Rect::from_min_size(
                        Pos2::new(row_rect.left() + 5.0, row_rect.top() + 7.0),
                        egui::vec2(24.0, 24.0),
                    );
                    let accent = rec.accent_rgb
                        .or_else(|| crate::icons::dominant_rgb_for(&rec.app_id, &rec.app_name))
                        .unwrap_or([120, 130, 145]);
                    draw_notice_badge_icon_ui(ui, ir, &rec.app_id, &rec.app_name, accent, dark);
                    if rec.unread {
                        ui.painter().circle_filled(
                            Pos2::new(ir.right() - 1.5, ir.top() + 1.5),
                            3.5,
                            Color32::from_rgb(56, 152, 255),
                        );
                    }

                    let text_left = ir.right() + 6.0;
                    let text_right = row_rect.right() - 5.0;
                    let ts_str = format_notice_relative_time(rec.at, true);
                    let ts_galley = ui.painter().layout_no_wrap(
                        ts_str,
                        theme::font(9.0, W::Regular),
                        secondary_ink,
                    );
                    let ts_w = ts_galley.size().x;
                    ui.painter().galley(
                        Pos2::new(text_right - ts_w, row_rect.top() + 5.5),
                        ts_galley,
                        secondary_ink,
                    );
                    let title_max_w = (text_right - ts_w - 5.0 - text_left).max(24.0);
                    let fit_title = fit_text_ui(ui, &rec.title, 10.6, W::Bold, title_max_w);
                    let title_galley = ui.painter().layout_no_wrap(
                        fit_title,
                        theme::font(10.6, W::Bold),
                        primary_ink,
                    );
                    ui.painter().galley(
                        Pos2::new(text_left, row_rect.top() + 4.5),
                        title_galley,
                        primary_ink,
                    );

                    let snippet_raw = if show_preview {
                        if rec.body.trim().is_empty() {
                            rec.app_name.clone()
                        } else {
                            rec.body.replace('\n', " ")
                        }
                    } else {
                        crate::locale::tx("内容已隐藏")
                    };
                    let snippet = fit_text_ui(
                        ui,
                        &snippet_raw,
                        9.8,
                        W::Regular,
                        (text_right - text_left).max(24.0),
                    );
                    let sub_galley = ui.painter().layout_no_wrap(
                        snippet,
                        theme::font(9.8, W::Regular),
                        secondary_ink,
                    );
                    ui.painter().galley(
                        Pos2::new(text_left, row_rect.top() + 21.0),
                        sub_galley,
                        secondary_ink,
                    );

                    if row_resp.clicked() {
                        clicked_vis = Some((vis_idx, real_idx));
                    }
                }
            });

        if let Some((vis_idx, real_idx)) = clicked_vis {
            self.notice_selected_idx = Some(vis_idx);
            self.notice_menu_open = false;
            if let Some(item) = self.notification_log.items.get_mut(real_idx) {
                if item.unread {
                    item.unread = false;
                    self.notification_log.save();
                }
            }
        }

        if self.notice_menu_open {
            let mw = 104.0_f32;
            let mh_box = 78.0_f32;
            let mx = panel_right - mw;
            let my = 62.0_f32;
            let menu_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            let (menu_bg, menu_border, menu_ink, danger_ink) = match self.settings.skin {
                crate::model::Skin::Cream => (
                    Color32::from_rgba_unmultiplied(255, 245, 232, 244),
                    Color32::from_rgba_unmultiplied(46, 32, 22, 34),
                    Color32::from_rgb(46, 32, 22),
                    Color32::from_rgb(208, 48, 48),
                ),
                crate::model::Skin::GlassLight => (
                    Color32::from_rgba_unmultiplied(248, 250, 254, 238),
                    Color32::from_black_alpha(28),
                    Color32::from_rgb(22, 22, 26),
                    Color32::from_rgb(214, 48, 48),
                ),
                crate::model::Skin::LiquidGlass => (
                    Color32::from_rgba_unmultiplied(36, 40, 48, 184),
                    Color32::from_white_alpha(58),
                    Color32::WHITE,
                    Color32::from_rgb(252, 128, 128),
                ),
                crate::model::Skin::GlassDark => (
                    Color32::from_rgba_unmultiplied(26, 28, 34, 218),
                    Color32::from_white_alpha(36),
                    Color32::WHITE,
                    Color32::from_rgb(248, 113, 113),
                ),
                crate::model::Skin::Fluid => (
                    Color32::from_rgba_unmultiplied(32, 35, 42, 206),
                    Color32::from_white_alpha(40),
                    Color32::WHITE,
                    Color32::from_rgb(248, 113, 113),
                ),
            };
            c.fill(mx, my, mw, mh_box, 9.0, menu_bg);
            c.stroke(mx, my, mw, mh_box, 9.0, 0.9, menu_border);
            let items = [("刷新系统通知", 0u8), ("发送测试通知", 1), ("清空全部通知", 2)];
            for (idx, (lbl, act)) in items.iter().enumerate() {
                let iy = my + 4.0 + idx as f32 * 23.0;
                let ih = c
                    .hit(mx + 3.0, iy, mw - 6.0, 21.0, ("nc-pop", *act))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (ihv, _) = c.hover_t(&ih);
                if ihv > 0.02 {
                    let hv_fill = if dark {
                        Color32::from_white_alpha((ihv * 28.0) as u8)
                    } else {
                        Color32::from_black_alpha((ihv * 18.0) as u8)
                    };
                    c.fill(mx + 3.0, iy, mw - 6.0, 21.0, 6.0, hv_fill);
                }
                let col = if *act == 2 { danger_ink } else { menu_ink };
                c.centered_text(mx + 12.0, iy + 10.5, lbl, 10.5, W::Regular, col, H::Left);
                if ih.clicked() {
                    self.notice_menu_open = false;
                    match *act {
                        0 => cmds.push(Cmd::SyncWindowsNotifications),
                        1 => self.push_test_reveal_notification(),
                        _ => {
                            self.notification_log.clear();
                            self.notice_selected_idx = Some(0);
                            self.say("已清空通知历史");
                        }
                    }
                }
            }
            let menu_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((menu_from, menu_to));
        }
    }

    fn draw_mail_empty_wide(
        &mut self,
        c: &Card,
        panel_left: f32,
        panel_right: f32,
        body_top: f32,
        body_bottom: f32,
    ) {
        let dark = !matches!(self.settings.skin, crate::model::Skin::GlassLight | crate::model::Skin::Cream);
        let primary_ink = if dark { theme::WHITE } else { Color32::from_gray(24) };
        let secondary_ink = if dark { theme::GRAY } else { Color32::from_gray(96) };
        let w = (panel_right - panel_left).max(200.0);
        let h = (body_bottom - body_top).max(120.0);
        let cx = panel_left + w * 0.5;
        let cy = body_top + h * 0.5;

        let keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        let bg = if dark {
            Color32::from_rgba_unmultiplied(16, 18, 24, 152)
        } else {
            Color32::from_rgba_unmultiplied(245, 247, 252, 224)
        };
        c.fill(panel_left, body_top, w, h, 14.0, bg);
        crate::notice_glow::paint_notice_glow_rounded(
            &c.painter,
            c.rect(panel_left, body_top, w, h),
            14.0 * c.s,
            [56, 189, 248],
            if dark { [16, 18, 24] } else { [245, 247, 252] },
            dark,
        );
        c.stroke(
            panel_left,
            body_top,
            w,
            h,
            14.0,
            0.8,
            if dark { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(18) },
        );

        let ic_x = cx;
        let ic_y = cy - 36.0;
        c.fill(ic_x - 16.0, ic_y - 12.0, 32.0, 24.0, 7.0, Color32::from_rgba_unmultiplied(56, 189, 248, 38));
        c.stroke(ic_x - 10.0, ic_y - 7.0, 20.0, 14.0, 2.5, 1.35, Color32::from_rgb(56, 189, 248));
        c.seg((ic_x - 9.0, ic_y - 5.8), (ic_x, ic_y + 1.4), 1.3, Color32::from_rgb(56, 189, 248));
        c.seg((ic_x, ic_y + 1.4), (ic_x + 9.0, ic_y - 5.8), 1.3, Color32::from_rgb(56, 189, 248));

        c.centered_text(cx, cy - 2.0, "还没有配置邮箱", 14.0, W::Bold, primary_ink, H::Center);
        let sub_hint = c.fit("在设置 → 邮箱中添加账号，支持验证码自动识别与邮箱整理", 10.0, W::Regular, (w - 24.0).max(120.0));
        c.centered_text(
            cx,
            cy + 18.0,
            &sub_hint,
            10.0,
            W::Regular,
            secondary_ink,
            H::Center,
        );
        let btn_w = (c.text_w("去添加邮箱", 11.2, W::Bold) + 28.0).clamp(104.0, 220.0);
        let btn_h = 26.0_f32;
        let (go, gc) = capsule(
            c,
            cx - btn_w * 0.5,
            cy + 36.0,
            btn_w,
            btn_h,
            "mail-setup-wide",
            Color32::from_rgb(56, 152, 255),
            Color32::from_rgb(76, 168, 255),
        );
        gc.centered_text(cx, cy + 49.0, "去添加邮箱", 11.2, W::Bold, Color32::WHITE, H::Center);
        let keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        self.panel_keep_ranges.push((keep_from, keep_to));
        if go.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_mail_settings();
        }
    }

    fn draw_brim_mail_center(
        &mut self,
        c: &Card,
        cmds: &mut Vec<Cmd>,
        panel_left: f32,
        panel_right: f32,
        body_top: f32,
        body_bottom: f32,
    ) {
        use crate::mail_manage::{Action, Folder};
        let dark = !matches!(self.settings.skin, crate::model::Skin::GlassLight | crate::model::Skin::Cream);
        let notice_pal = crate::theme::IslandSurfacePalette::for_dark(dark);
        let surface_rgb = if dark { [18, 20, 26] } else { [245, 247, 252] };
        let primary_ink = notice_pal.text_primary;
        let secondary_ink = notice_pal.text_secondary;
        let folder = self.mail.manage.folder();
        let trash = folder == Folder::Trash;
        let total_w = (panel_right - panel_left).max(280.0);
        let ratio = self.notice_split_ratio.clamp(0.42, 0.54);
        let split_x = panel_left + total_w * ratio;
        let left_w = (split_x - 6.0 - panel_left).max(120.0);
        let card_h = (body_bottom - body_top).max(120.0);
        let left_rect = c.rect(panel_left, body_top, left_w, card_h);

        let cached_mail_rows = self.mail_rows().to_vec();
        let indices: Vec<usize> = cached_mail_rows
            .iter()
            .enumerate()
            .filter(|(_, m)| trash || !self.mail.manage.unread_only || self.mail_seen(m, folder) == Some(false))
            .map(|(i, _)| i)
            .collect();

        let sel_id = egui::Id::new(("brim-mail-selected", trash));
        let stored_sel = c.ui.ctx().data(|d| d.get_temp::<(String, u32)>(sel_id));
        let active_real = stored_sel
            .as_ref()
            .and_then(|(acc, uid)| {
                indices
                    .iter()
                    .copied()
                    .find(|&idx| cached_mail_rows[idx].uid == *uid && cached_mail_rows[idx].account.eq_ignore_ascii_case(acc))
            })
            .or_else(|| {
                if !trash && self.settings.mail_code {
                    self.visible_mail_code().and_then(|otp| {
                        indices.iter().copied().find(|&idx| {
                            cached_mail_rows[idx].uid == otp.uid
                                && cached_mail_rows[idx].account.eq_ignore_ascii_case(&otp.account)
                        })
                    })
                } else {
                    None
                }
            })
            .or_else(|| indices.first().copied());

        let card_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        let left_bg = if dark {
            notice_pal.card_bg
        } else {
            Color32::from_rgba_unmultiplied(245, 247, 252, 232)
        };
        c.fill(panel_left, body_top, left_w, card_h, 14.0, left_bg);

        if let Some(real_idx) = active_real {
            let raw = cached_mail_rows[real_idx].clone();
            let hidden = self.mail_code_hidden(&raw);
            let disp = self.display_mail(&raw);
            let seen = self.mail_seen(&raw, folder) == Some(true);
            let ready = self.mail_ready(&disp.account, folder);
            let accent = if disp.code.is_some() || hidden {
                [52, 211, 153]
            } else {
                [56, 189, 248]
            };
            crate::notice_glow::paint_notice_glow_rounded(
                &c.painter,
                left_rect,
                14.0 * c.s,
                accent,
                surface_rgb,
                dark,
            );
            c.stroke(
                panel_left,
                body_top,
                left_w,
                card_h,
                14.0,
                0.8,
                if dark { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(18) },
            );
            let card_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((card_from, card_to));

            let status_txt = if trash {
                "回收站"
            } else if disp.code.is_some() {
                "验证码邮件"
            } else if !seen {
                "未读邮件"
            } else {
                "邮件预览"
            };
            c.text(panel_left + 14.0, body_top + 18.0, status_txt, 10.2, W::Semibold, secondary_ink, H::Left);
            let t_short = disp.time.rsplit(' ').next().unwrap_or(&disp.time);
            c.text(split_x - 20.0, body_top + 18.0, t_short, 10.0, W::Regular, secondary_ink, H::Right);

            // 信封徽章 + 发件人 & 主题
            let ic_x = panel_left + 14.0;
            let ic_y = body_top + 28.0;
            let ic_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            c.fill(
                ic_x,
                ic_y,
                34.0,
                34.0,
                9.0,
                Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 42),
            );
            let ic_col = Color32::from_rgb(accent[0], accent[1], accent[2]);
            c.stroke(ic_x + 8.0, ic_y + 11.0, 18.0, 12.0, 2.0, 1.2, ic_col);
            c.seg((ic_x + 8.6, ic_y + 11.8), (ic_x + 17.0, ic_y + 17.5), 1.15, ic_col);
            c.seg((ic_x + 17.0, ic_y + 17.5), (ic_x + 25.4, ic_y + 11.8), 1.15, ic_col);
            let ic_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((ic_from, ic_to));

            let tx = ic_x + 42.0;
            let tw = (left_w - 68.0).max(56.0);
            let fit_from = c.fit(&disp.from, 11.0, W::Semibold, tw);
            c.text(tx, ic_y + 12.0, &fit_from, 11.0, W::Semibold, secondary_ink, H::Left);
            let fit_subj = c.fit(&disp.subject, 12.6, W::Bold, tw);
            c.text(tx, ic_y + 30.0, &fit_subj, 12.6, W::Bold, primary_ink, H::Left);

            let bar_cy = body_bottom - 18.0;
            let btn_r = 11.0_f32;
            let body_y = body_top + 70.0;
            let max_body_bottom = (bar_cy - btn_r - 8.0).max(body_y + 18.0);
            let mut next_y = body_y;

            if hidden {
                let rev_hit = c
                    .hit(panel_left + 14.0, next_y, left_w - 28.0, 28.0, ("mail-spot-reveal", disp.uid))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (rh, _) = c.hover_t(&rev_hit);
                let box_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                c.fill(
                    panel_left + 14.0,
                    next_y,
                    left_w - 28.0,
                    28.0,
                    8.0,
                    Color32::from_rgba_unmultiplied(52, 211, 153, (28.0 + rh * 24.0) as u8),
                );
                let rev_text = c.fit("验证码已隐藏 · 点击查看 15 秒", 9.4, W::Semibold, (left_w - 40.0).max(60.0));
                c.centered_text(panel_left + left_w * 0.5, next_y + 14.0, &rev_text, 9.4, W::Semibold, Color32::from_rgb(52, 211, 153), H::Center);
                let box_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                self.panel_keep_ranges.push((box_from, box_to));
                if rev_hit.clicked() {
                    self.reveal_mail_code(&raw);
                }
                next_y += 34.0;
            } else if let Some(code_str) = disp.code.as_deref().filter(|s| !s.is_empty()) {
                let copied_id = egui::Id::new("brim-mail-spot-copied");
                let copied_now = c.ui.ctx()
                    .data(|d| d.get_temp::<(String, f64)>(copied_id))
                    .is_some_and(|(stored, at)| stored == code_str && self.t - at < 2.2);
                let otp_hit = c
                    .hit(panel_left + 14.0, next_y, left_w - 28.0, 34.0, ("mail-spot-otp", disp.uid))
                    .on_hover_text(crate::locale::tx("点击复制验证码"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (oh, _) = c.hover_t(&otp_hit);
                let box_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                c.fill(
                    panel_left + 14.0,
                    next_y,
                    left_w - 28.0,
                    34.0,
                    9.0,
                    Color32::from_rgba_unmultiplied(16, 185, 129, (34.0 + oh * 28.0) as u8),
                );
                c.stroke(
                    panel_left + 14.0,
                    next_y,
                    left_w - 28.0,
                    34.0,
                    9.0,
                    0.8,
                    Color32::from_rgba_unmultiplied(52, 211, 153, if copied_now { 160 } else { 80 }),
                );
                c.centered_text(panel_left + 24.0, next_y + 17.0, code_str, 16.5, W::Bold, Color32::from_rgb(74, 222, 128), H::Left);
                c.centered_text(
                    split_x - 30.0,
                    next_y + 17.0,
                    if copied_now { "已复制 ✓" } else { "点击复制" },
                    10.0,
                    W::Semibold,
                    if copied_now { Color32::from_rgb(74, 222, 128) } else { secondary_ink },
                    H::Right,
                );
                let box_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                self.panel_keep_ranges.push((box_from, box_to));
                if otp_hit.clicked() {
                    #[cfg(not(test))]
                    {
                        let _ = crate::auralsle_otp::copy_code(code_str);
                    }
                    cmds.push(Cmd::Copy(code_str.to_owned()));
                    self.code_copied(code_str);
                    c.ui.ctx().data_mut(|d| d.insert_temp(copied_id, (code_str.to_owned(), self.t)));
                }
                next_y += 40.0;
            } else if let Some(m) = &disp.meeting {
                let ignored = self.mail_event_ignored(m);
                let mt_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                c.text(
                    panel_left + 14.0,
                    next_y + 12.0,
                    &c.fit(&format!("{} · {}", if ignored { "已忽略日程" } else { "日程" }, m.at), 10.2, W::Semibold, left_w - 28.0),
                    10.2,
                    W::Semibold,
                    if ignored { theme::DIM } else { Color32::from_rgb(74, 222, 128) },
                    H::Left,
                );
                let mt_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                self.panel_keep_ranges.push((mt_from, mt_to));
                next_y += 20.0;
            }

            if next_y + 14.0 < max_body_bottom {
                let acc_line = c.fit(&format!("收件：{}", disp.account), 9.6, W::Regular, left_w - 28.0);
                c.text(panel_left + 14.0, next_y + 10.0, &acc_line, 9.6, W::Regular, secondary_ink, H::Left);
                next_y += 17.0;
            }
            if next_y + 16.0 < max_body_bottom {
                let summary_raw = disp.summary.trim();
                let snippet_text = if summary_raw.is_empty() {
                    disp.subject.as_str()
                } else {
                    summary_raw
                };
                let body_col = if dark { Color32::from_gray(218) } else { Color32::from_gray(46) };
                let max_lines = (((max_body_bottom - next_y) / 15.5).floor() as usize).clamp(1, 4);
                let lines = c.wrap(snippet_text, 10.8, W::Regular, (left_w - 28.0).max(56.0), max_lines);
                for (li, line) in lines.iter().enumerate() {
                    c.text(panel_left + 14.0, next_y + 11.0 + li as f32 * 15.5, line, 10.8, W::Regular, body_col, H::Left);
                }
            }

            // 底部动作按钮：删除/恢复 + 已读/未读 + 白色圆形「查看详情 ↗」
            let btns_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            let btn_bg = if dark { Color32::from_white_alpha(24) } else { Color32::from_black_alpha(14) };
            let btn_hv = if dark { Color32::from_white_alpha(44) } else { Color32::from_black_alpha(28) };

            let del_cx = panel_left + 26.0;
            let del_hit = c
                .hit(del_cx - btn_r, bar_cy - btn_r, btn_r * 2.0, btn_r * 2.0, ("mail-spot-del", disp.uid))
                .on_hover_text(if trash {
                    "恢复到收件箱"
                } else if self.settings.mail_sync_operations {
                    "移到邮箱回收站"
                } else {
                    "移到本机回收站"
                })
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (dh, _) = c.hover_t(&del_hit);
            c.circle(del_cx, bar_cy, btn_r, paint::mix(btn_bg, btn_hv, dh));
            if trash {
                c.centered_text(del_cx, bar_cy, "↺", 12.0, W::Bold, Color32::from_rgb(96, 165, 250), H::Center);
            } else {
                paint::trash_can(c, del_cx, bar_cy, 10.5, primary_ink);
            }
            if del_hit.clicked() && ready {
                self.mail_manage_request(Some(&disp.account), folder, Action::Move { uid: disp.uid });
            }

            if !trash {
                let seen_cx = panel_left + 59.0;
                let seen_hit = c
                    .hit(seen_cx - btn_r, bar_cy - btn_r, btn_r * 2.0, btn_r * 2.0, ("mail-spot-seen", disp.uid))
                    .on_hover_text(crate::locale::tx(if seen { "标为未读" } else { "标为已读" }))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (sh, _) = c.hover_t(&seen_hit);
                c.circle(seen_cx, bar_cy, btn_r, paint::mix(btn_bg, btn_hv, sh));
                c.ring(seen_cx, bar_cy, 5.2, 1.15, primary_ink);
                paint::check(c, seen_cx, bar_cy, 6.2, if seen { 1.0 } else { 0.0 }, 1.2, primary_ink);
                if seen_hit.clicked() && ready {
                    self.mail_manage_request(Some(&disp.account), folder, Action::Read { uid: disp.uid, seen: !seen });
                }
            }

            if !self.mail.manage.message.is_empty() {
                let msg_x = if trash { panel_left + 48.0 } else { panel_left + 80.0 };
                let msg_max_w = (split_x - 48.0 - msg_x).max(30.0);
                c.text(
                    msg_x,
                    bar_cy + 3.5,
                    &c.fit(&self.mail.manage.message, 8.8, W::Regular, msg_max_w),
                    8.8,
                    W::Regular,
                    secondary_ink,
                    H::Left,
                );
            }

            let open_r = 12.0_f32;
            let open_cx = panel_left + left_w - 10.0 - open_r;
            let open_hit = c
                .hit(open_cx - open_r, bar_cy - open_r, open_r * 2.0, open_r * 2.0, ("mail-spot-open", disp.uid))
                .on_hover_text(crate::locale::tx("查看完整正文"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (oh, _) = c.hover_t(&open_hit);
            let open_bg = if dark {
                paint::mix(Color32::from_gray(236), Color32::WHITE, oh)
            } else {
                paint::mix(Color32::from_gray(36), Color32::BLACK, oh)
            };
            let open_fg = if dark { Color32::from_gray(20) } else { Color32::WHITE };
            c.circle(open_cx, bar_cy, open_r, open_bg);
            draw_mini_open_arrow_icon(c, open_cx, bar_cy, open_fg);
            let btns_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((btns_from, btns_to));
            if open_hit.clicked() {
                self.mail_open(&raw);
            }
        } else {
            c.stroke(
                panel_left,
                body_top,
                left_w,
                card_h,
                14.0,
                0.8,
                if dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(18) },
            );
            let card_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((card_from, card_to));
            let empty_msg = if !self.mail.manage.pending.is_empty() {
                "正在同步邮件…"
            } else if trash {
                "回收站为空"
            } else if self.mail.manage.unread_only {
                "没有未读邮件"
            } else {
                "暂无邮件"
            };
            c.centered_text(panel_left + left_w * 0.5, body_top + card_h * 0.48, empty_msg, 12.5, W::Semibold, secondary_ink, H::Center);
        }

        // 中线拖拽调宽
        c.seg(
            (split_x, body_top + 6.0),
            (split_x, body_bottom - 6.0),
            1.0,
            if dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(18) },
        );
        if c.live {
            let drag_rect = c.rect(split_x - 3.5, body_top + 4.0, 7.0, card_h - 8.0);
            let drag = c
                .ui
                .interact(drag_rect, egui::Id::new("brim-mail-split-drag"), egui::Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if drag.dragged() {
                if let Some(pos) = c.ui.ctx().pointer_interact_pos() {
                    let lx = (pos.x - c.origin.x) / c.s;
                    self.notice_split_ratio = ((lx - panel_left) / total_w).clamp(0.38, 0.54);
                }
            }
        }

        // 右栏可滚动邮件列表
        let list_left = split_x + 10.0;
        let list_w = (panel_right - list_left).max(120.0);
        let scroll_top = body_top + 2.0;
        let scroll_h = (body_bottom - scroll_top).max(48.0);
        let scroll_rect = c.rect(list_left, scroll_top, list_w, scroll_h);
        if indices.is_empty() {
            let empty_msg = if !self.mail.manage.pending.is_empty() {
                "正在同步邮件…"
            } else if trash {
                "回收站为空"
            } else if self.mail.manage.unread_only {
                "没有未读邮件"
            } else {
                "还没有收到邮件"
            };
            c.centered_text(list_left + list_w * 0.5, scroll_top + scroll_h * 0.48, empty_msg, 11.5, W::Regular, secondary_ink, H::Center);
            return;
        }
        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("brim-mail-scroll-ui", trash, self.mail.manage.unread_only, c.live)),
            egui::UiBuilder::new()
                .max_rect(scroll_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.set_clip_rect(scroll_rect.intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        let mut action_to_run: Option<(String, Action)> = None;
        let mut select_row: Option<mail::Item> = None;
        let mut open_row: Option<mail::Item> = None;
        egui::ScrollArea::vertical()
            .id_salt(("brim-mail-list", trash, self.mail.manage.unread_only))
            .max_height(scroll_h * c.s)
            .auto_shrink([false, false])
            .show_rows(&mut content, 42.0 * c.s, indices.len(), |ui, range| {
                for i in range {
                    let raw = cached_mail_rows[indices[i]].clone();
                    let disp = self.display_mail(&raw);
                    let hidden = self.mail_code_hidden(&raw);
                    let seen = self.mail_seen(&raw, folder);
                    let ready = self.mail_ready(&disp.account, folder);
                    let is_sel = active_real == Some(indices[i]);
                    let row_w = ui.available_width().max(60.0);
                    let (row_rect, row_resp) = ui.allocate_exact_size(egui::vec2(row_w, 40.0), egui::Sense::click());
                    let row_resp = row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let hovered = ui.ctx().pointer_hover_pos().is_some_and(|p| row_rect.contains(p) && ui.clip_rect().contains(p));
                    let row_fill = if is_sel {
                        if dark { Color32::from_white_alpha(24) } else { Color32::from_black_alpha(18) }
                    } else if hovered {
                        if dark { Color32::from_white_alpha(14) } else { Color32::from_black_alpha(10) }
                    } else {
                        Color32::TRANSPARENT
                    };
                    if row_fill != Color32::TRANSPARENT {
                        ui.painter().rect_filled(row_rect, 9.0, row_fill);
                    }

                    let dot_x = row_rect.left() + 8.0;
                    let dot_y = row_rect.top() + 13.0;
                    let has_code = disp.code.is_some();
                    if has_code {
                        ui.painter().circle_filled(Pos2::new(dot_x, dot_y), 3.0, Color32::from_rgb(74, 222, 128));
                    } else if seen == Some(false) && !trash {
                        ui.painter().circle_filled(Pos2::new(dot_x, dot_y), 2.8, Color32::from_rgb(56, 152, 255));
                    }

                    let text_left = row_rect.left() + 16.0;
                    let text_right = row_rect.right() - 8.0;
                    let mut acted = false;
                    let right_reserve = if hovered && ready {
                        if trash {
                            let rest_r = Rect::from_min_max(Pos2::new(text_right - 34.0, row_rect.top() + 4.0), Pos2::new(text_right, row_rect.top() + 22.0));
                            let rh = ui.interact(rest_r, ui.id().with(("bm-rest", disp.uid, &disp.account)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            let g = ui.painter().layout_no_wrap("恢复".into(), theme::font(9.5, W::Semibold), theme::BLUE);
                            ui.painter().galley(Pos2::new(text_right - g.size().x, row_rect.top() + 6.0), g, theme::BLUE);
                            if rh.clicked() {
                                action_to_run = Some((disp.account.clone(), Action::Move { uid: disp.uid }));
                                acted = true;
                            }
                            40.0
                        } else {
                            let seen_r = Rect::from_min_max(Pos2::new(text_right - 40.0, row_rect.top() + 4.0), Pos2::new(text_right - 20.0, row_rect.top() + 22.0));
                            let del_r = Rect::from_min_max(Pos2::new(text_right - 20.0, row_rect.top() + 4.0), Pos2::new(text_right, row_rect.top() + 22.0));
                            let sh = ui.interact(seen_r, ui.id().with(("bm-seen", disp.uid, &disp.account)), egui::Sense::click()).on_hover_text(crate::locale::tx(if seen == Some(true) { "标为未读" } else { "标为已读" })).on_hover_cursor(egui::CursorIcon::PointingHand);
                            let dh = ui.interact(del_r, ui.id().with(("bm-del", disp.uid, &disp.account)), egui::Sense::click()).on_hover_text(crate::locale::tx("删除")).on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.painter().circle_stroke(seen_r.center(), 4.5, egui::Stroke::new(1.1_f32, secondary_ink));
                            let sg = ui.painter().layout_no_wrap(if seen == Some(true) { "✓" } else { "" }.into(), theme::font(8.0, W::Bold), secondary_ink);
                            ui.painter().galley(seen_r.center() - sg.size() * 0.5, sg, secondary_ink);
                            let dg = ui.painter().layout_no_wrap("✕".into(), theme::font(9.5, W::Semibold), if dh.hovered() { Color32::from_rgb(248, 113, 113) } else { secondary_ink });
                            ui.painter().galley(del_r.center() - dg.size() * 0.5, dg, secondary_ink);
                            if sh.clicked() {
                                action_to_run = Some((disp.account.clone(), Action::Read { uid: disp.uid, seen: seen != Some(true) }));
                                acted = true;
                            } else if dh.clicked() {
                                action_to_run = Some((disp.account.clone(), Action::Move { uid: disp.uid }));
                                acted = true;
                            }
                            44.0
                        }
                    } else {
                        let t_short = disp.time.rsplit(' ').next().unwrap_or(&disp.time).to_owned();
                        let tg = ui.painter().layout_no_wrap(t_short, theme::font(9.5, W::Regular), secondary_ink);
                        let tw = tg.size().x;
                        ui.painter().galley(Pos2::new(text_right - tw, row_rect.top() + 5.5), tg, secondary_ink);
                        tw + 6.0
                    };

                    let title_ink = if seen == Some(true) && !is_sel { secondary_ink } else { primary_ink };
                    let fit_from = fit_text_ui(ui, &disp.from, 11.2, W::Bold, (text_right - right_reserve - text_left).max(30.0));
                    let fg = ui.painter().layout_no_wrap(fit_from, theme::font(11.2, W::Bold), title_ink);
                    ui.painter().galley(Pos2::new(text_left, row_rect.top() + 4.5), fg, title_ink);

                    let subj_label = if hidden { format!("[已隐藏] {}", disp.subject) } else { disp.subject.clone() };
                    let fit_subj = fit_text_ui(ui, &subj_label, 9.8, W::Regular, (text_right - text_left).max(30.0));
                    let sg = ui.painter().layout_no_wrap(fit_subj, theme::font(9.8, W::Regular), secondary_ink);
                    ui.painter().galley(Pos2::new(text_left, row_rect.top() + 21.0), sg, secondary_ink);

                    if !acted && row_resp.double_clicked() {
                        open_row = Some(raw);
                    } else if !acted && row_resp.clicked() {
                        if is_sel {
                            open_row = Some(raw);
                        } else {
                            select_row = Some(raw);
                        }
                    }
                }
            });

        if let Some((acc, act)) = action_to_run {
            self.mail_manage_request(Some(&acc), folder, act);
        } else if let Some(item) = open_row {
            self.mail_open(&item);
        } else if let Some(item) = select_row {
            c.ui.ctx().data_mut(|d| d.insert_temp(sel_id, (item.account, item.uid)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mail_detail_wide(
        &mut self,
        c: &Card,
        raw: &mail::Item,
        cmds: &mut Vec<Cmd>,
        panel_left: f32,
        panel_right: f32,
        body_top: f32,
        body_bottom: f32,
    ) {
        let dark = !matches!(self.settings.skin, crate::model::Skin::GlassLight | crate::model::Skin::Cream);
        let primary_ink = if dark { theme::WHITE } else { Color32::from_gray(24) };
        let secondary_ink = if dark { theme::GRAY } else { Color32::from_gray(96) };
        let hidden = self.mail_code_hidden(raw);
        let display = self.display_mail(raw);
        let item = &display;
        let body = self.mail_body_lines(item);
        let card_w = (panel_right - panel_left).max(240.0);
        let card_h = (body_bottom - body_top).max(140.0);

        let keep_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        let bg = if dark {
            Color32::from_rgba_unmultiplied(16, 18, 24, 156)
        } else {
            Color32::from_rgba_unmultiplied(245, 247, 252, 226)
        };
        c.fill(panel_left, body_top, card_w, card_h, 14.0, bg);
        c.stroke(
            panel_left,
            body_top,
            card_w,
            card_h,
            14.0,
            0.8,
            if dark { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(18) },
        );
        let keep_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        self.panel_keep_ranges.push((keep_from, keep_to));

        let inner_l = panel_left + 14.0;
        let inner_r = panel_right - 14.0;
        let back = c.hit(inner_r - 40.0, body_top + 6.0, 40.0, 18.0, ("mail-wide-back", item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand);
        let bh = c.hover_t(&back).0;
        c.text(inner_r, body_top + 18.0, "返回", 10.5, W::Semibold, if bh > 0.5 { primary_ink } else { secondary_ink }, H::Right);
        if back.clicked() {
            self.mail.open_uid = None;
            return;
        }

        let read = c.hit(inner_r - 102.0, body_top + 6.0, 56.0, 18.0, ("mail-wide-read", &item.account, item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand);
        c.text(inner_r - 48.0, body_top + 18.0, "阅读全文", 10.2, W::Regular, if read.hovered() { theme::BLUE } else { secondary_ink }, H::Right);
        if read.clicked() {
            self.mail_open_reader(raw);
        }

        let folder = self.mail.manage.folder();
        let ready = self.mail_ready(&item.account, folder);
        let seen = self.mail_seen(raw, folder) == Some(true);
        let seen_x = if folder == crate::mail_manage::Folder::Inbox {
            let del_hit = c.hit(inner_r - 140.0, body_top + 6.0, 34.0, 18.0, ("mail-wide-del", item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand);
            c.text(inner_r - 108.0, body_top + 18.0, "删除", 10.0, W::Regular, if ready { Color32::from_rgb(248, 113, 113) } else { theme::DIM }, H::Right);
            if del_hit.clicked() && ready {
                self.mail_manage_request(Some(&item.account), folder, crate::mail_manage::Action::Move { uid: item.uid });
            }
            inner_r - 146.0
        } else {
            inner_r - 108.0
        };
        let status = if folder == crate::mail_manage::Folder::Trash { "恢复" } else if seen { "标为未读" } else { "标为已读" };
        c.text(seen_x, body_top + 18.0, status, 10.0, W::Regular, if ready { theme::BLUE } else { theme::DIM }, H::Right);
        if c.hit(seen_x - 48.0, body_top + 6.0, 48.0, 18.0, ("mail-wide-seen", item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && ready {
            let action = if folder == crate::mail_manage::Folder::Trash {
                crate::mail_manage::Action::Move { uid: item.uid }
            } else {
                crate::mail_manage::Action::Read { uid: item.uid, seen: !seen }
            };
            self.mail_manage_request(Some(&item.account), folder, action);
        }

        let ai_x = seen_x - 52.0;
        let ai_hit = c.hit(ai_x - 48.0, body_top + 6.0, 48.0, 18.0, ("mail-wide-ai-extract", item.uid))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(crate::locale::tx("用 Ollama / AI 提炼邮件摘要、待办与日程"));
        c.text(ai_x, body_top + 18.0, "✨ 提炼", 10.0, W::Semibold, if ai_hit.hovered() { theme::WHITE } else { Color32::from_rgb(167, 139, 250) }, H::Right);
        if ai_hit.clicked() {
            let full_body = body
                .as_ref()
                .iter()
                .map(|l| l.text.as_str())
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            let text_payload = if full_body.trim().is_empty() {
                format!("{}\n{}", item.subject, item.summary.as_ref())
            } else {
                format!("{}\n\n{}", item.subject, full_body)
            };
            crate::ai_workflow::trigger_message_extract(item.subject.clone(), text_payload, c.ui.ctx().clone());
        }

        let from = c.fit(&item.from, 11.5, W::Semibold, (ai_x - 54.0 - inner_l).max(52.0));
        c.text(inner_l, body_top + 18.0, &from, 11.5, W::Semibold, primary_ink, H::Left);

        let subject = c.fit(&item.subject, 13.5, W::Bold, (inner_r - inner_l).max(80.0));
        c.text(inner_l, body_top + 38.0, &subject, 13.5, W::Bold, primary_ink, H::Left);
        c.text(inner_r, body_top + 53.0, &item.time, 10.0, W::Regular, secondary_ink, H::Right);
        let account = format!("收件邮箱：{}", item.account);
        c.text(inner_l, body_top + 53.0, &c.fit(&account, 10.0, W::Regular, (inner_r - inner_l - 90.0).max(80.0)), 10.0, W::Regular, secondary_ink, H::Left);
        c.seg((inner_l, body_top + 61.0), (inner_r, body_top + 61.0), 0.7, Color32::from_white_alpha(20));

        let foot_h = 28.0_f32;
        let foot_y = body_bottom - foot_h;
        let scroll_h = (foot_y - 4.0 - (body_top + 65.0)).max(36.0);
        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("mail-wide-content", &item.account, item.uid, c.live)),
            egui::UiBuilder::new()
                .max_rect(c.rect(inner_l, body_top + 65.0, inner_r - inner_l, scroll_h))
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.set_clip_rect(c.rect(inner_l, body_top + 65.0, inner_r - inner_l, scroll_h).intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        content.spacing_mut().item_spacing.y = 6.0 * c.s;
        content.style_mut().spacing.scroll.floating = false;
        content.spacing_mut().scroll.bar_width = 4.0 * c.s;
        egui::ScrollArea::vertical()
            .id_salt(("mail-wide-body", &item.account, item.uid))
            .max_height(scroll_h * c.s)
            .auto_shrink([false, false])
            .show(&mut content, |ui| {
                if !body.is_empty() {
                    crate::mail_reader::body_ui(ui, body.as_ref(), 11.5 * c.s);
                } else if item.links.is_empty() {
                    ui.label(egui::RichText::new(crate::locale::tx("（这封邮件没有正文）")).font(c.font(12.0, W::Regular)).color(theme::DIM));
                }
                for link in &item.links {
                    let text = format!("{} ↗", c.fit(&link.label, 12.0, W::Regular, (inner_r - inner_l - 24.0).max(80.0)));
                    if ui.add(egui::Link::new(egui::RichText::new(text).font(c.font(12.0, W::Regular)).color(theme::BLUE))).on_hover_text(&link.url).clicked() {
                        cmds.push(Cmd::OpenUrl(link.url.clone()));
                    }
                }
            });

        c.seg((inner_l, foot_y), (inner_r, foot_y), 0.7, Color32::from_white_alpha(20));
        let fy = foot_y + 18.0;
        if hidden {
            c.text(inner_l, fy, "验证码已隐藏（不代表失效）", 10.8, W::Regular, secondary_ink, H::Left);
            c.text(inner_r, fy, "查看 15 秒", 10.5, W::Semibold, theme::BLUE, H::Right);
            if c.hit(inner_r - 76.0, foot_y + 2.0, 76.0, 24.0, ("mail-wide-reveal", item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.reveal_mail_code(raw);
            }
        } else if let Some(m) = &item.meeting {
            let ignored = self.mail_event_ignored(m);
            c.text(inner_l, fy, &format!("{} · {}", if ignored { "已忽略" } else { "日程" }, m.at), 10.5, W::Regular, if ignored { theme::DIM } else { theme::GREEN }, H::Left);
            c.text(inner_r, fy, if ignored { "恢复日程" } else { "忽略日程" }, 10.5, W::Regular, secondary_ink, H::Right);
            if c.hit(inner_r - 60.0, foot_y + 2.0, 60.0, 24.0, ("mail-wide-event", item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.toggle_mail_event(m);
            }
        } else if let Some(code) = &item.code {
            let label = format!("验证码 {code}");
            let w = c.text(inner_l, fy, &label, 13.0, W::Semibold, theme::GREEN, H::Left);
            c.text(inner_l + w + 8.0, fy, "点击复制", 10.5, W::Regular, secondary_ink, H::Left);
            if c.hit(inner_l - 4.0, foot_y + 2.0, w + 70.0, 24.0, ("mail-wide-code", item.uid)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                cmds.push(Cmd::Copy(code.clone()));
                self.code_copied(code);
            }
        } else if !self.mail.manage.message.is_empty() {
            c.text(inner_r, fy, &c.fit(&self.mail.manage.message, 9.5, W::Regular, 220.0), 9.5, W::Regular, secondary_ink, H::Right);
        }
    }

    /// 岛内邮件详情可滚动，也可以进入独立窗口阅读全文。
    pub(crate) fn mail_detail(&mut self, c: &Card, raw: &mail::Item, cmds: &mut Vec<Cmd>) {
        let hidden=self.mail_code_hidden(raw);
        let display=self.display_mail(raw);let item=&display;
        let body=self.mail_body_lines(item);
        c.fill(36.0, 36.0, 347.0, 168.0, 11.0, theme::CARD);
        let back = c.hit(330.0, 42.0, 44.0, 14.0, ("mail-back", item.uid));
        let bh = c.hover_t(&back).0;
        c.text(374.0, 50.0, "返回", 10.5, W::Regular, if bh > 0.5 { theme::WHITE } else { theme::GRAY }, H::Right);
        if back.clicked() {
            self.mail.open_uid = None;
            return;
        }
        let folder=self.mail.manage.folder();let ready=self.mail_ready(&item.account,folder);
        let seen=self.mail_seen(raw,folder)==Some(true);
        let status=if folder==crate::mail_manage::Folder::Trash{"恢复"}else if seen{"标为未读"}else{"标为已读"};
        c.text(215.0,50.0,status,9.0,W::Regular,if ready{theme::BLUE}else{theme::DIM},H::Right);
        if c.hit(166.0,39.0,50.0,18.0,("mail-detail-seen",item.uid)).clicked()&&ready{
            let action=if folder==crate::mail_manage::Folder::Trash{crate::mail_manage::Action::Move{uid:item.uid}}else{crate::mail_manage::Action::Read{uid:item.uid,seen:!seen}};
            self.mail_manage_request(Some(&item.account),folder,action);
        }
        if folder==crate::mail_manage::Folder::Inbox{
            c.text(252.0,50.0,"删除",9.0,W::Regular,if ready{theme::RED}else{theme::DIM},H::Right);
            if c.hit(220.0,39.0,35.0,18.0,("mail-detail-delete",item.uid)).on_hover_text(crate::locale::tx(if self.settings.mail_sync_operations{"移到邮箱回收站"}else{"移到本机回收站，不更改邮箱"})).clicked()&&ready{self.mail_manage_request(Some(&item.account),folder,crate::mail_manage::Action::Move{uid:item.uid});}
        }
        let from = c.fit(&item.from, 11.5, W::Semibold, 98.0);
        c.text(46.0, 50.0, &from, 11.5, W::Semibold, theme::WHITE, H::Left);
        let ai_hit = c.hit(158.0, 39.0, 48.0, 18.0, ("mail-detail-ai-extract", item.uid))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(crate::locale::tx("用 AI 提炼此邮件摘要、待办与日程"));
        c.text(204.0, 50.0, "✨ 提炼", 9.6, W::Semibold, if ai_hit.hovered() { theme::WHITE } else { Color32::from_rgb(167, 139, 250) }, H::Right);
        if ai_hit.clicked() {
            let full_body = body
                .as_ref()
                .iter()
                .map(|l| l.text.as_str())
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            let text_payload = if full_body.trim().is_empty() {
                format!("{}\n{}", item.subject, item.summary.as_ref())
            } else {
                format!("{}\n\n{}", item.subject, full_body)
            };
            crate::ai_workflow::trigger_message_extract(item.subject.clone(), text_payload, c.ui.ctx().clone());
        }
        let read=c.hit(266.0,42.0,60.0,14.0,("mail-read",&item.account,item.uid)).on_hover_text(crate::locale::tx("在独立窗口阅读完整正文"));
        c.text(324.0,50.0,"阅读全文",10.5,W::Regular,if read.hovered(){theme::BLUE}else{theme::GRAY},H::Right);
        if read.clicked(){self.mail_open_reader(raw);}
        let subject = c.fit(&item.subject, 13.5, W::Semibold, 328.0);
        c.text(46.0, 73.0, &subject, 13.5, W::Semibold, theme::WHITE, H::Left);
        c.hit(46.0,58.0,328.0,20.0,("mail-subject",&item.account,item.uid)).on_hover_text(&item.subject);
        c.text(374.0, 88.0, &item.time, 10.0, W::Regular, Color32::from_gray(170), H::Right);
        let account=format!("收件邮箱：{}",item.account);
        c.text(46.0,88.0,&c.fit(&account,10.0,W::Regular,230.0),10.0,W::Regular,Color32::from_gray(175),H::Left);
        c.hit(46.0,76.0,230.0,16.0,("mail-account",&item.account,item.uid)).on_hover_text(&account);

        // 正文和链接共用滚动区域，会议与验证码操作保留在底部。
        let mut content=egui::Ui::new(c.ui.ctx().clone(),egui::Id::new(("mail-content",&item.account,item.uid,c.live)),
            egui::UiBuilder::new().max_rect(c.rect(46.0,94.0,328.0,82.0)).layer_id(c.painter.layer_id()).style(c.ui.style().clone()));
        content.set_clip_rect(c.rect(46.0,94.0,328.0,82.0).intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {content.disable();}
        content.spacing_mut().item_spacing.y=6.0*c.s;
        content.style_mut().spacing.scroll.floating=false;
        content.spacing_mut().scroll.bar_width=4.0*c.s;
        egui::ScrollArea::vertical().id_salt(("mail-body",&item.account,item.uid)).max_height(82.0*c.s).auto_shrink([false,false]).show(&mut content,|ui|{
            if !body.is_empty() {
                crate::mail_reader::body_ui(ui,body.as_ref(),11.5*c.s);
            }else if item.links.is_empty(){
                ui.label(egui::RichText::new(crate::locale::tx("（这封邮件没有正文）")).font(c.font(12.0,W::Regular)).color(theme::DIM));
            }
            for link in &item.links {
                let text=format!("{} ↗",c.fit(&link.label,12.0,W::Regular,295.0));
                if ui.add(egui::Link::new(egui::RichText::new(text).font(c.font(12.0,W::Regular)).color(theme::BLUE))).on_hover_text(&link.url).clicked(){
                    cmds.push(Cmd::OpenUrl(link.url.clone()));
                }
            }
        });

        if !self.mail.manage.message.is_empty(){
            c.text(374.0,172.0,&c.fit(&self.mail.manage.message,8.0,W::Regular,150.0),8.0,W::Regular,theme::GRAY,H::Right);
            c.hit(220.0,162.0,156.0,15.0,"mail-detail-status").on_hover_text(&self.mail.manage.message);
        }
        // 底部一行：会议时间（绿）优先，其次验证码（点一下复制）。
        c.seg((46.0,181.0),(374.0,181.0),0.6,Color32::from_gray(48));
        let y = 196.0;
        if hidden {
            c.text(46.0,y,"验证码已隐藏（不代表失效）",11.0,W::Regular,theme::GRAY,H::Left);
            c.text(374.0,y,"查看 15 秒",10.5,W::Regular,theme::BLUE,H::Right);
            if c.hit(290.0,y-14.0,86.0,24.0,("mail-reveal",item.uid)).clicked(){self.reveal_mail_code(raw);}
        } else if let Some(m) = &item.meeting {
            let ignored=self.mail_event_ignored(m);
            c.text(46.0,y,&format!("{} · {}",if ignored{"已忽略"}else{"日程"},m.at),10.5,W::Regular,if ignored{theme::DIM}else{theme::GREEN},H::Left);
            let label=if ignored{"恢复日程"}else{"忽略日程"};
            c.text(374.0,y,label,10.5,W::Regular,theme::GRAY,H::Right);
            if c.hit(316.0,y-14.0,60.0,24.0,("mail-ignore-event",item.uid)).on_hover_text(&m.title).clicked(){self.toggle_mail_event(m);}
        } else if let Some(code) = &item.code {
            let label = format!("验证码 {code}");
            let w = c.text(46.0, y, &label, 13.0, W::Semibold, theme::GREEN, H::Left);
            c.text(46.0 + w + 6.0, y, "点击复制", 10.5, W::Regular, theme::DIM, H::Left);
            let hit = c.hit(42.0, y - 14.0, w + 60.0, 24.0, ("mail-detail-code", item.uid));
            if hit.clicked() {
                cmds.push(Cmd::Copy(code.clone()));
                self.code_copied(code);
            }
        }
    }

    /// 完美复刻 flyl1u/fly-island 的「消息岛」UI（图七）：
    /// 顶部水平排列 `[微信 •]`、`[QQ n]`、`[邮箱 n]` 图标胶囊切换栏 + 右侧清空电源图标，
    /// 下方为高对比分割线消息流列表（加粗发送者/群名、正文摘要、右侧 HH:MM 时间戳与独立滚动条）。
    pub(crate) fn draw_fly_message_island(&mut self, c: &Card, cmds: &mut Vec<Cmd>) {
        let cfg_now = crate::auralsle_ai_status::config::get();
        // source_id: 0 = 邮箱（默认第一个！）, 1 = 微信, 2 = QQ
        let cur_src = (cfg_now.msg_island_filter % 3) as usize;
        let order = cfg_now.msg_hub_order;
        let wx_cnt = self.pending_messengers.iter().filter(|u| u.source == crate::app::Messenger::Wechat).count()
            + self.notification_log.items.iter().filter(|r| r.app_name.contains("微信") || r.app_id.contains("wechat") || r.app_id.contains("weixin")).count();
        let qq_cnt = self.pending_messengers.iter().filter(|u| u.source == crate::app::Messenger::Qq).count()
            + self.notification_log.items.iter().filter(|r| is_strict_qq_chat_record(r)).count();
        let mail_cnt = self.mail.recent.len();

        let ctx_msg = c.ui.ctx().clone();
        let active_pos = order.iter().position(|&id| (id as usize).min(2) == cur_src).unwrap_or(0);
        let target_tab_x = 40.0 + (active_pos as f32) * (66.0 + 7.0);
        let slide_tab_x = ctx_msg.animate_value_with_time(egui::Id::new("fly-msg-tab-slide-x"), target_tab_x, 0.18);
        if (slide_tab_x - target_tab_x).abs() > 0.2 {
            ctx_msg.request_repaint();
        }
        // [需求 11 · React Bits 丝滑滑动胶囊底座]
        c.fill(slide_tab_x, 12.0, 66.0, 24.0, 8.0, Color32::from_white_alpha(22));
        c.stroke(slide_tab_x, 12.0, 66.0, 24.0, 8.0, 0.9, crate::auralsle_ai_status::plugins::active_accent_color().gamma_multiply(0.85));

        let sw_id = egui::Id::new("fly-msg-last-src");
        let sw_at_id = egui::Id::new("fly-msg-sw-at");
        let last_src = ctx_msg.data(|d| d.get_temp::<usize>(sw_id)).unwrap_or(cur_src);
        if last_src != cur_src {
            let now_s = self.t;
            ctx_msg.data_mut(|d| {
                d.insert_temp(sw_id, cur_src);
                d.insert_temp(sw_at_id, now_s);
            });
        }
        let sw_at = ctx_msg.data(|d| d.get_temp::<f64>(sw_at_id)).unwrap_or(0.0);
        let msg_enter_t = if sw_at <= 0.0 {
            1.0_f32
        } else {
            let el = ((self.t - sw_at) as f32 / 0.22).clamp(0.0, 1.0);
            if el < 0.995 {
                ctx_msg.request_repaint();
            }
            1.0 - (1.0 - el).powi(3)
        };

        let mut tab_x = 40.0_f32;
        for &raw_id in &order {
            let src_id = (raw_id as usize).min(2);
            let (name, cnt) = match src_id {
                0 => ("邮箱", mail_cnt),
                1 => ("微信", wx_cnt),
                _ => ("QQ", qq_cnt),
            };
            let selected = cur_src == src_id;
            let name_w = c.text_w(name, 10.0, if selected { W::Bold } else { W::Semibold });
            let pill_w = (26.0 + name_w + if cnt > 0 { 22.0 } else { 10.0 }).clamp(54.0, 86.0);
            let pill_y = 12.0_f32;
            let pill_h = 24.0_f32;
            // 精致图标：0=矢量信封邮箱图标, 1=微信图标, 2=QQ图标
            let ic_x = tab_x + 14.0;
            let ic_y = pill_y + 12.0;
            if src_id == 0 {
                // 精致圆角信封图标（替代原本简陋的双圆点）
                c.fill(ic_x - 7.5, ic_y - 6.0, 15.0, 12.0, 3.2, Color32::from_rgb(56, 189, 248));
                c.stroke(ic_x - 5.2, ic_y - 3.8, 10.4, 7.6, 1.2, 1.05, Color32::WHITE);
                c.seg((ic_x - 4.8, ic_y - 3.2), (ic_x, ic_y + 0.6), 1.05, Color32::WHITE);
                c.seg((ic_x, ic_y + 0.6), (ic_x + 4.8, ic_y - 3.2), 1.05, Color32::WHITE);
            } else if src_id == 1 {
                crate::extras::messenger_icon(&c.scaled(ic_x, ic_y, 0.82), ic_x, ic_y, crate::app::Messenger::Wechat);
            } else {
                crate::extras::messenger_icon(&c.scaled(ic_x, ic_y, 0.82), ic_x, ic_y, crate::app::Messenger::Qq);
            }
            let max_name_w = (pill_w - 26.0 - if cnt > 0 { 20.0 } else { 6.0 }).max(20.0);
            let tab_wt = if selected { W::Bold } else { W::Semibold };
            c.text(
                tab_x + 25.5,
                pill_y + 16.2,
                &c.fit(name, 10.0, tab_wt, max_name_w),
                10.0,
                tab_wt,
                if selected { theme::WHITE } else { theme::GRAY },
                H::Left,
            );
            if cnt > 0 {
                c.text(tab_x + pill_w - 7.5, pill_y + 16.0, &cnt.min(99).to_string(), 9.0, W::Semibold, theme::GRAY, H::Right);
            }
            if c.hit(tab_x, pill_y, pill_w, pill_h, ("fly-msg-tab", src_id)).clicked() {
                self.open_msg_detail = None;
                crate::auralsle_ai_status::config::update(|cfg| cfg.msg_island_filter = src_id as u8);
            }
            tab_x += pill_w + 5.0;
        }

        // 胶囊栏右侧：同行排列 `[排序]` + `[🗑 清空]`（已移除旧版邮箱岛入口，全面统一使用消息岛）
        let ord_w = (c.text_w("排序", 8.0, W::Semibold) + 14.0).clamp(36.0, 56.0);
        let ord_x = (328.0 - ord_w).max(tab_x + 2.0);
        let (ord_r, ord_b) = capsule(c, ord_x, 15.0, ord_w, 18.0, "fly-msg-order-btn", Color32::from_white_alpha(14), Color32::from_white_alpha(26));
        ord_b.text(ord_x + ord_w * 0.5, 27.5, &ord_b.fit("排序", 8.0, W::Semibold, ord_w - 6.0), 8.0, W::Semibold, theme::GRAY, H::Center);
        if ord_r.on_hover_text(crate::locale::tx("切换 邮箱 / 微信 / QQ 选项卡顺序")).clicked() {
            let next_order = match order {
                [0, 1, 2] => [1, 2, 0],
                [1, 2, 0] => [0, 2, 1],
                [0, 2, 1] => [1, 0, 2],
                [1, 0, 2] => [2, 1, 0],
                _ => [0, 1, 2],
            };
            crate::auralsle_ai_status::config::update(|cfg| {
                cfg.msg_hub_order = next_order;
                cfg.msg_island_filter = next_order[0];
            });
        }

        let (clr_r, clr_b) = capsule(
            c,
            332.0,
            15.0,
            46.0,
            18.0,
            "fly-msg-clear-btn",
            Color32::from_rgba_unmultiplied(239, 68, 68, 38),
            Color32::from_rgba_unmultiplied(239, 68, 68, 76),
        );
        paint::trash_can(&clr_b, 341.5, 24.0, 9.0, Color32::from_rgb(252, 165, 165));
        clr_b.text(360.5, 27.5, "清空", 8.0, W::Semibold, Color32::from_rgb(254, 202, 202), H::Center);
        if clr_r.on_hover_text(crate::locale::tx("一键清空当前分栏的历史消息与未读提醒")).clicked() {
            self.open_msg_detail = None;
            if cur_src == 1 {
                self.notification_log.items.retain(|r| {
                    !(r.app_name.contains("微信")
                        || r.app_id.contains("wechat")
                        || r.app_id.contains("weixin")
                        || r.body.contains("微信"))
                });
                self.notification_log.save();
                self.pending_messengers.retain(|u| u.source != crate::app::Messenger::Wechat);
                self.say("已清空微信历史消息");
            } else if cur_src == 2 {
                self.notification_log.items.retain(|r| !is_strict_qq_chat_record(r));
                self.notification_log.save();
                self.pending_messengers.retain(|u| u.source != crate::app::Messenger::Qq);
                self.say("已清空 QQ 历史消息");
            } else {
                self.mail.recent.clear();
                self.say("已清空邮箱历史消息列表");
            }
        }

        let slot_filter_id = egui::Id::new(("fly-msg-slot-filter", cur_src));
        let mut slot_filter = if cur_src == 1 || cur_src == 2 {
            ctx_msg.data(|d| d.get_temp::<u8>(slot_filter_id)).unwrap_or(0).min(4)
        } else {
            0
        };
        let mut list_top = 43.0_f32;
        if cur_src == 1 || cur_src == 2 {
            let mut main_cnt = 0usize;
            let mut clone_cnt = 0usize;
            let mut pc_cnt = 0usize;
            let mut mirror_cnt = 0usize;
            for r in &self.notification_log.items {
                let matched = if cur_src == 1 {
                    r.app_name.contains("微信") || r.app_id.contains("wechat") || r.app_id.contains("weixin") || r.body.contains("微信")
                } else {
                    is_strict_qq_chat_record(r)
                };
                if matched {
                    if is_clone_notification_record(r) {
                        clone_cnt += 1;
                    } else {
                        main_cnt += 1;
                    }
                    if is_mirrored_notification_record(r) {
                        mirror_cnt += 1;
                    } else {
                        pc_cnt += 1;
                    }
                }
            }
            let total_cnt = main_cnt + clone_cnt;
            let chips = [
                (0u8, format!("全部({total_cnt})")),
                (4u8, format!("电脑({pc_cnt})")),
                (3u8, format!("手机({mirror_cnt})")),
                (1u8, format!("主应用({main_cnt})")),
                (2u8, format!("分身({clone_cnt})")),
            ];
            let mut sx = 40.0_f32;
            for (fid, label) in chips {
                let cw = (c.text_w(&label, 8.2, W::Semibold) + 12.0).clamp(40.0, 76.0);
                let active = slot_filter == fid;
                let hit = c.hit(sx, 41.5, cw, 16.0, ("fly-msg-slot-chip", cur_src, fid));
                let bg = if active {
                    if fid == 2 || fid == 3 {
                        Color32::from_rgba_unmultiplied(16, 185, 129, 64)
                    } else {
                        Color32::from_white_alpha(30)
                    }
                } else if hit.hovered() {
                    Color32::from_white_alpha(18)
                } else {
                    Color32::from_white_alpha(9)
                };
                c.fill(sx, 41.5, cw, 16.0, 6.0, bg);
                if active {
                    let bcol = if fid == 2 || fid == 3 {
                        Color32::from_rgb(52, 211, 153)
                    } else {
                        crate::auralsle_ai_status::plugins::active_accent_color()
                    };
                    c.stroke(sx, 41.5, cw, 16.0, 6.0, 0.8, bcol.gamma_multiply(0.85));
                }
                let tcol = if active { theme::WHITE } else { theme::GRAY };
                c.text(sx + cw * 0.5, 52.3, &label, 8.1, if active { W::Bold } else { W::Semibold }, tcol, H::Center);
                if hit.clicked() && slot_filter != fid {
                    slot_filter = fid;
                    ctx_msg.data_mut(|d| d.insert_temp(slot_filter_id, fid));
                }
                sx += cw + 4.5;
            }
            list_top = 62.0;
        }

        // 收集当前分栏的消息列表（带帧间缓存：仅当通知数/邮件数/分栏/主分身筛选变化时重建，滑动列表时零分配！）
        // Row: (title, body, time_str, unread_opt, mail_opt, slot_tag, source_tag)
        type MsgRowTuple = (
            String,
            String,
            String,
            Option<crate::app::Unread>,
            Option<(String, u32)>,
            Option<(&'static str, bool)>,
            Option<(&'static str, bool)>,
        );
        static MSG_ROWS_CACHE: std::sync::OnceLock<std::sync::Mutex<((usize, u8, usize, i64, usize, u32), Vec<MsgRowTuple>)>> = std::sync::OnceLock::new();
        let notif_len = self.notification_log.items.len();
        let last_notif_ts = self.notification_log.items.first().map(|r| r.at).unwrap_or(0);
        let mail_len = self.mail.recent.len();
        let last_mail_uid = self.mail.recent.first().map(|m| m.uid).unwrap_or(0);
        let cache_key = (cur_src, slot_filter, notif_len, last_notif_ts, mail_len, last_mail_uid);
        let rows: Vec<MsgRowTuple> = {
            let mtx = MSG_ROWS_CACHE.get_or_init(|| std::sync::Mutex::new(((99, 0, 0, 0, 0, 0), Vec::new())));
            let mut guard = mtx.lock().unwrap();
            if guard.0 != cache_key {
                let mut built: Vec<MsgRowTuple> = Vec::new();
                if cur_src == 1 {
                    for r in &self.notification_log.items {
                        if r.app_name.contains("微信") || r.app_id.contains("wechat") || r.app_id.contains("weixin") || r.body.contains("微信") {
                            let is_clone = is_clone_notification_record(r);
                            let is_mirror = is_mirrored_notification_record(r);
                            if (slot_filter == 1 && is_clone)
                                || (slot_filter == 2 && !is_clone)
                                || (slot_filter == 3 && !is_mirror)
                                || (slot_filter == 4 && is_mirror)
                            {
                                continue;
                            }
                            let t_str = chrono::DateTime::from_timestamp(r.at, 0)
                                .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
                                .unwrap_or_else(|| "刚刚".into());
                            let title = if r.title.is_empty() || r.title == "微信" || r.title == "微信分身" {
                                r.body.split_once(':').or_else(|| r.body.split_once('：')).map(|(a, _)| a.trim().to_owned()).unwrap_or_else(|| if is_clone { "微信分身".into() } else { "微信消息".into() })
                            } else {
                                r.title.strip_prefix("微信 · ").map(str::to_owned).unwrap_or_else(|| r.title.clone())
                            };
                            let body = r.body.split_once(':').or_else(|| r.body.split_once('：')).map(|(_, b)| b.trim().to_owned()).unwrap_or_else(|| r.body.clone());
                            built.push((title, body, t_str, Some(self.latest_unread(crate::app::Messenger::Wechat)), None, notification_record_slot_tag(r), Some(notification_record_source_badge(r))));
                        }
                    }
                } else if cur_src == 2 {
                    for r in &self.notification_log.items {
                        if is_strict_qq_chat_record(r) {
                            let is_clone = is_clone_notification_record(r);
                            let is_mirror = is_mirrored_notification_record(r);
                            if (slot_filter == 1 && is_clone)
                                || (slot_filter == 2 && !is_clone)
                                || (slot_filter == 3 && !is_mirror)
                                || (slot_filter == 4 && is_mirror)
                            {
                                continue;
                            }
                            let t_str = chrono::DateTime::from_timestamp(r.at, 0)
                                .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
                                .unwrap_or_else(|| "刚刚".into());
                            let title = r.title.strip_prefix("QQ · ").map(str::to_owned).unwrap_or_else(|| r.title.clone());
                            built.push((title, r.body.clone(), t_str, Some(self.latest_unread(crate::app::Messenger::Qq)), None, notification_record_slot_tag(r), Some(notification_record_source_badge(r))));
                        }
                    }
                } else {
                    for m in self.mail_rows().into_iter().take(24) {
                        let disp = self.display_mail(&m);
                        let t_short = disp.time.rsplit(' ').next().unwrap_or(&disp.time).to_string();
                        built.push((disp.from, disp.subject, t_short, None, Some((m.account.clone(), m.uid)), None, None));
                    }
                }
                guard.0 = cache_key;
                guard.1 = built;
            }
            guard.1.clone()
        };

        let otp_mail = if cur_src == 0 && self.settings.mail_code && !self.mail.manage.trash_open {
            self.visible_mail_code().cloned().or_else(|| {
                self.mail_rows()
                    .iter()
                    .find(|m| m.code.is_some() && !self.mail_code_hidden(m))
                    .cloned()
            })
        } else {
            None
        };
        let otp_uid_account = otp_mail
            .as_ref()
            .map(|m| (m.account.clone(), m.uid));

        if rows.is_empty() && otp_mail.is_none() {
            let line_y = if cur_src == 1 || cur_src == 2 { 60.0 } else { 41.0 };
            c.seg((40.0, line_y), (376.0, line_y), 0.7, Color32::from_white_alpha(18));
            let empty_title = match (cur_src, slot_filter) {
                (1, 2) => "暂无微信分身历史消息",
                (1, 3) => "暂无微信手机镜像消息",
                (1, 4) => "暂无微信电脑通知消息",
                (1, 1) => "暂无微信主应用历史消息",
                (1, _) => "暂无微信历史消息",
                (2, 2) => "暂无 QQ 分身历史消息",
                (2, 3) => "暂无 QQ 手机镜像消息",
                (2, 4) => "暂无 QQ 电脑通知消息",
                (2, 1) => "暂无 QQ 主应用历史消息",
                (2, _) => "暂无 QQ 历史消息",
                _ => "暂无邮箱消息",
            };
            c.text(209.0, 122.0, empty_title, 12.0, W::Bold, Color32::from_rgb(161, 161, 170), H::Center);
            c.text(209.0, 142.0, "收到新消息后将在此处实时聚合展示", 9.5, W::Regular, theme::DIM, H::Center);
            return;
        }

        // 顶部分割线
        let line_y = if cur_src == 1 || cur_src == 2 { 60.0 } else { 41.0 };
        c.seg((40.0, line_y), (376.0, line_y), 0.7, Color32::from_white_alpha(18));

        // 列表渲染区（充分利用加长后的岛体高度，完整容纳消息与分身区分标记！）
        let tab_inset = if !cfg!(test) && crate::auralsle_ai_status::config::get().bottom_tabs_active() {
            8.0
        } else {
            0.0
        };
        let msg_bottom = ((self.h.pos / c.s) - 22.0 - 25.0 - tab_inset).max(168.0);
        if let Some(raw_otp) = &otp_mail {
            let disp = self.display_mail(raw_otp);
            if let Some(code_str) = disp.code.as_deref().filter(|s| !s.is_empty()) {
                let card_x = 40.0_f32;
                let card_y = list_top + 4.0;
                let card_w = 136.0_f32;
                let card_h = (msg_bottom - card_y).clamp(94.0, 120.0);
                let copied_id = egui::Id::new("fly-msg-inline-otp-copied");
                let copied_now = ctx_msg
                    .data(|d| d.get_temp::<(String, f64)>(copied_id))
                    .is_some_and(|(stored, at)| stored == code_str && self.t - at < 2.2);
                let hit = c
                    .hit(card_x, card_y, card_w, card_h, ("fly-msg-inline-otp", raw_otp.uid))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::locale::tx(&format!("点击复制来自 {} 的验证码 {code_str}", disp.from)));
                let card_bg = if hit.hovered() {
                    Color32::from_white_alpha(22)
                } else {
                    Color32::from_white_alpha(13)
                };
                let card_border = Color32::from_white_alpha(if copied_now { 68 } else { 24 });
                c.fill(card_x, card_y, card_w, card_h, 11.0, card_bg);
                c.stroke(card_x, card_y, card_w, card_h, 11.0, 0.85, card_border);
                c.text(card_x + 11.0, card_y + 18.0, "验证码", 10.2, W::Regular, theme::GRAY, H::Left);
                let code_size = 23.0 * (114.0 / c.text_w(code_str, 23.0, W::Bold).max(1.0)).min(1.0);
                c.text(card_x + 11.0, card_y + 46.0, code_str, code_size, W::Bold, theme::GREEN, H::Left);
                let sender_fit = c.fit(&disp.from, 9.8, W::Regular, card_w - 22.0);
                c.text(card_x + 11.0, card_y + 68.0, &sender_fit, 9.8, W::Regular, Color32::from_gray(190), H::Left);
                c.text(
                    card_x + 11.0,
                    card_y + card_h - 14.0,
                    if copied_now { "已复制 ✓" } else { "点击复制" },
                    10.0,
                    W::Semibold,
                    if copied_now { theme::GREEN } else { theme::DIM },
                    H::Left,
                );
                if hit.clicked() {
                    #[cfg(not(test))]
                    {
                        let _ = crate::auralsle_otp::copy_code(code_str);
                    }
                    cmds.push(Cmd::Copy(code_str.to_owned()));
                    self.code_copied(code_str);
                    ctx_msg.data_mut(|d| d.insert_temp(copied_id, (code_str.to_owned(), self.t)));
                    ctx_msg.request_repaint_after(std::time::Duration::from_secs(2));
                }
            }
        }
        let has_inline_otp = otp_mail
            .as_ref()
            .and_then(|m| self.display_mail(m).code)
            .is_some_and(|s| !s.is_empty());
        let list_left = if has_inline_otp { 184.0 } else { 40.0 };
        let list_rect = Rect::from_min_max(Pos2::new(list_left, list_top), Pos2::new(378.0, msg_bottom));
        let row_h = 44.0_f32;
        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("fly-msg-hub-list", cur_src, c.live)),
            egui::UiBuilder::new()
                .max_rect(c.rect(list_rect.left(), list_rect.top(), list_rect.width(), list_rect.height()))
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.set_clip_rect(c.rect(list_rect.left(), list_rect.top(), list_rect.width(), list_rect.height()).intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        content.spacing_mut().item_spacing.y = 0.0;
        content.spacing_mut().scroll.floating = false;
        content.spacing_mut().scroll.bar_width = 3.5 * c.s;
        egui::ScrollArea::vertical()
            .id_salt(("fly-msg-hub-scroll", cur_src, c.live))
            .max_height(list_rect.height() * c.s)
            .auto_shrink([false, false])
            .show_rows(&mut content, row_h * c.s, rows.len(), |ui, range| {
                for idx in range {
                    let (ref title, ref body, ref time_str, unread_opt, ref mail_opt, slot_tag, source_tag) = rows[idx];
                    let r_w = list_rect.width() - 10.0;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(r_w * c.s, row_h * c.s), egui::Sense::hover());
                    let edge_a = Self::scroll_row_edge_alpha(rect, ui.clip_rect(), c.s);
                    if edge_a <= 0.02 {
                        continue;
                    }
                    let stagger = ((idx.min(5) as f32) * 0.06).min(0.30);
                    let row_ease = ((msg_enter_t - stagger) / (1.0 - stagger).max(0.25)).clamp(0.0, 1.0);
                    let row_ease = 1.0 - (1.0 - row_ease).powi(3);
                    let y_lift = (1.0 - row_ease) * 8.0 * c.s;
                    let mut rc = Card::new(ui, rect.min + egui::vec2(0.0, y_lift), ui.clip_rect()).faded((0.25 + 0.75 * row_ease) * edge_a);
                    rc.s = c.s;
                    rc.live = c.live && edge_a > 0.25;
                    let hit = rc.hit(0.0, 0.0, r_w, row_h - 1.0, ("fly-msg-row", cur_src, idx));
                    if hit.hovered() {
                        rc.fill(0.0, 1.0, r_w, row_h - 2.0, 7.0, Color32::from_white_alpha(14));
                    }
                    let is_otp_row = cur_src == 0
                        && has_inline_otp
                        && otp_uid_account.as_ref().is_some_and(|(o_acc, o_uid)| {
                            mail_opt.as_ref().is_some_and(|(acc, uid)| uid == o_uid && acc.eq_ignore_ascii_case(o_acc))
                        });
                    let title_x = if is_otp_row {
                        rc.circle(5.5, 12.2, 2.5, Color32::from_rgb(74, 222, 128));
                        12.5
                    } else {
                        4.0
                    };
                    let slot_reserve = if let Some((tag_label, _)) = slot_tag {
                        rc.text_w(tag_label, 7.8, W::Semibold) + 14.0
                    } else {
                        0.0
                    };
                    let src_reserve = if let Some((src_label, _)) = source_tag {
                        rc.text_w(src_label, 7.5, W::Semibold) + 12.0
                    } else {
                        0.0
                    };
                    let badge_reserve = slot_reserve + src_reserve;
                    let t_fit = rc.fit(title, 11.2, W::Bold, (r_w - 52.0 - badge_reserve - (title_x - 4.0)).max(46.0));
                    rc.text(title_x, 16.5, &t_fit, 11.2, W::Bold, theme::WHITE, H::Left);
                    let mut tag_x = title_x + rc.text_w(&t_fit, 11.2, W::Bold) + 6.0;
                    if let Some((tag_label, is_clone)) = slot_tag {
                        let bw = rc.text_w(tag_label, 7.8, W::Semibold) + 10.0;
                        let bx = tag_x.min(r_w - 46.0 - src_reserve - bw);
                        let (bg_col, fg_col) = if is_clone {
                            (Color32::from_rgba_unmultiplied(16, 185, 129, 52), Color32::from_rgb(110, 231, 183))
                        } else {
                            (Color32::from_rgba_unmultiplied(56, 189, 248, 42), Color32::from_rgb(125, 211, 252))
                        };
                        rc.fill(bx, 6.5, bw, 13.5, 4.0, bg_col);
                        rc.centered_text(bx + bw * 0.5, 13.2, tag_label, 7.8, W::Semibold, fg_col, H::Center);
                        tag_x = bx + bw + 4.0;
                    }
                    if let Some((src_label, is_mirror)) = source_tag {
                        let bw = rc.text_w(src_label, 7.5, W::Semibold) + 8.0;
                        let bx = tag_x.min(r_w - 46.0 - bw);
                        let (bg_col, fg_col) = if is_mirror {
                            (Color32::from_rgba_unmultiplied(16, 185, 129, 44), Color32::from_rgb(110, 231, 183))
                        } else {
                            (Color32::from_rgba_unmultiplied(148, 163, 184, 36), Color32::from_rgb(203, 213, 225))
                        };
                        rc.fill(bx, 6.5, bw, 13.5, 4.0, bg_col);
                        rc.centered_text(bx + bw * 0.5, 13.2, src_label, 7.5, W::Semibold, fg_col, H::Center);
                    }
                    rc.text(r_w - 4.0, 16.0, time_str, 9.2, W::Regular, theme::GRAY, H::Right);
                    let b_fit = rc.fit(body, 10.0, W::Regular, (r_w - title_x - 8.0).max(48.0));
                    rc.text(title_x, 34.0, &b_fit, 10.0, W::Regular, Color32::from_gray(178), H::Left);
                    rc.seg((2.0, row_h - 0.6), (r_w - 2.0, row_h - 0.6), 0.6, Color32::from_white_alpha(14));
                    if hit.clicked() {
                        if let Some(u) = unread_opt {
                            let app_name = u.source.name().to_owned();
                            self.open_msg_detail = Some(crate::app::MsgDetail {
                                app_name,
                                title: title.clone(),
                                body: body.clone(),
                                time_str: time_str.clone(),
                                slot_tag,
                                source_tag,
                                unread: u.pid.ne(&0).then_some(u),
                            });
                        } else if let Some((acc, uid)) = mail_opt.clone() {
                            self.mail.open_uid = Some((acc, uid));
                        }
                    }
                }
            });
    }

    /// 消息岛内通知/微信/QQ 消息正文详情卡片（支持完整正文滚动、复制、跳转原应用与返回列表）。
    #[allow(dead_code)]
    fn draw_msg_detail(
        &mut self,
        c: &Card,
        detail: &crate::app::MsgDetail,
        cmds: &mut Vec<Cmd>,
    ) {
        let extra_h = if !cfg!(test) && crate::auralsle_ai_status::config::get().bottom_tabs_active() {
            86.0
        } else {
            78.0
        };
        let card_h = ((self.h.pos / c.s) - extra_h).clamp(168.0, 240.0);
        c.fill(36.0, 36.0, 347.0, card_h, 11.0, theme::CARD);

        let title_str = if detail.title.trim().is_empty() {
            detail.app_name.as_str()
        } else {
            detail.title.as_str()
        };
        let mut right_reserve = 38.0_f32;
        // 右上角按钮：返回 / 复制 /（仅本地桌面客户端可打开应用）打开应用
        let back = c.hit(336.0, 42.0, 40.0, 16.0, "msg-detail-back");
        let bh = c.hover_t(&back).0;
        c.text(
            374.0,
            51.0,
            "返回",
            10.5,
            W::Regular,
            if bh > 0.5 { theme::WHITE } else { theme::GRAY },
            H::Right,
        );
        if back.clicked() {
            self.open_msg_detail = None;
            return;
        }

        let copy_hit = c.hit(296.0, 42.0, 36.0, 16.0, "msg-detail-copy");
        let ch = c.hover_t(&copy_hit).0;
        c.text(
            330.0,
            51.0,
            "复制",
            10.0,
            W::Regular,
            if ch > 0.5 { theme::WHITE } else { theme::BLUE },
            H::Right,
        );
        if copy_hit.clicked() {
            let txt = if detail.title.trim().is_empty() || detail.title == detail.app_name {
                detail.body.clone()
            } else {
                format!("{}\n{}", detail.title, detail.body)
            };
            cmds.push(Cmd::Copy(txt));
            self.say("已复制消息内容");
        }
        right_reserve += 40.0;

        let ai_hit = c.hit(252.0, 42.0, 42.0, 16.0, "msg-detail-ai-extract")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(crate::locale::tx("用 AI 提炼通知摘要、待办与日程"));
        let aih = c.hover_t(&ai_hit).0;
        c.text(
            290.0,
            51.0,
            "✨ 提炼",
            9.6,
            W::Semibold,
            if aih > 0.5 { theme::WHITE } else { Color32::from_rgb(167, 139, 250) },
            H::Right,
        );
        if ai_hit.clicked() {
            let text_payload = format!("{}\n{}", title_str, detail.body);
            crate::ai_workflow::trigger_message_extract(title_str.to_string(), text_payload, c.ui.ctx().clone());
        }
        right_reserve += 44.0;

        if let Some(u) = detail.unread.filter(|u| u.pid != 0) {
            let open_hit = c.hit(196.0, 42.0, 50.0, 16.0, "msg-detail-open-app");
            let oh = c.hover_t(&open_hit).0;
            c.text(
                244.0,
                51.0,
                "打开应用",
                9.6,
                W::Regular,
                if oh > 0.5 { theme::WHITE } else { theme::GRAY },
                H::Right,
            );
            if open_hit.clicked() {
                cmds.push(Cmd::ViewMessenger(u));
            }
            right_reserve += 54.0;
        }

        let title_fit = c.fit(title_str, 12.2, W::Bold, (328.0 - right_reserve).max(96.0));
        c.text(46.0, 51.0, &title_fit, 12.2, W::Bold, theme::WHITE, H::Left);

        let mut tag_x = 46.0_f32;
        if let Some((tag_label, is_clone)) = detail.slot_tag {
            let bw = c.text_w(tag_label, 8.0, W::Semibold) + 10.0;
            let (bg_col, fg_col) = if is_clone {
                (Color32::from_rgba_unmultiplied(16, 185, 129, 52), Color32::from_rgb(110, 231, 183))
            } else {
                (Color32::from_rgba_unmultiplied(56, 189, 248, 42), Color32::from_rgb(125, 211, 252))
            };
            c.fill(tag_x, 59.0, bw, 14.0, 4.0, bg_col);
            c.centered_text(tag_x + bw * 0.5, 66.0, tag_label, 8.0, W::Semibold, fg_col, H::Center);
            tag_x += bw + 5.0;
        }
        if let Some((src_label, is_mirror)) = detail.source_tag {
            let bw = c.text_w(src_label, 8.0, W::Semibold) + 10.0;
            let (bg_col, fg_col) = if is_mirror {
                (Color32::from_rgba_unmultiplied(16, 185, 129, 44), Color32::from_rgb(110, 231, 183))
            } else {
                (Color32::from_rgba_unmultiplied(148, 163, 184, 36), Color32::from_rgb(203, 213, 225))
            };
            c.fill(tag_x, 59.0, bw, 14.0, 4.0, bg_col);
            c.centered_text(tag_x + bw * 0.5, 66.0, src_label, 8.0, W::Semibold, fg_col, H::Center);
            tag_x += bw + 6.0;
        }
        if !detail.app_name.is_empty() && detail.app_name != title_str {
            c.text(
                tag_x,
                69.2,
                &c.fit(&detail.app_name, 9.2, W::Regular, (300.0 - tag_x).max(40.0)),
                9.2,
                W::Regular,
                Color32::from_gray(172),
                H::Left,
            );
        }
        c.text(374.0, 69.2, &detail.time_str, 9.2, W::Regular, theme::GRAY, H::Right);
        c.seg((46.0, 77.5), (374.0, 77.5), 0.7, Color32::from_white_alpha(20));

        let body_h = (card_h - 49.0).max(112.0);
        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("msg-detail-scroll-ui", detail.app_name.as_str(), detail.title.as_str(), c.live)),
            egui::UiBuilder::new()
                .max_rect(c.rect(46.0, 82.0, 328.0, body_h))
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.set_clip_rect(c.rect(46.0, 82.0, 328.0, body_h).intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        content.spacing_mut().scroll.floating = false;
        content.spacing_mut().scroll.bar_width = 4.0 * c.s;
        egui::ScrollArea::vertical()
            .id_salt(("msg-detail-body", detail.app_name.as_str(), detail.title.as_str()))
            .max_height(body_h * c.s)
            .auto_shrink([false, false])
            .show(&mut content, |ui| {
                let text = if detail.body.trim().is_empty() {
                    "（该通知没有正文内容）"
                } else {
                    detail.body.as_str()
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(text)
                            .font(c.font(11.5, W::Regular))
                            .color(Color32::from_rgb(232, 236, 244)),
                    )
                    .wrap(),
                );
            });
    }


    /// 绘制 Fly-Island 风格垃圾桶矢量图标 `🗑`
    fn draw_fly_trash_icon(c: &Card, cx: f32, cy: f32, col: Color32) {
        c.seg((cx - 4.8, cy - 3.6), (cx + 4.8, cy - 3.6), 1.2, col);
        c.seg((cx - 2.0, cy - 5.0), (cx + 2.0, cy - 5.0), 1.2, col);
        c.stroke(cx - 3.6, cy - 3.2, 7.2, 8.2, 1.2, 1.15, col);
        c.seg((cx - 1.3, cy - 1.2), (cx - 1.3, cy + 2.8), 1.0, col);
        c.seg((cx + 1.3, cy - 1.2), (cx + 1.3, cy + 2.8), 1.0, col);
    }

    /// 绘制 Fly-Island 风格五角星图标 `★`
    fn draw_fly_star_icon(c: &Card, cx: f32, cy: f32, r: f32, filled: bool, col: Color32) {
        let mut pts = Vec::with_capacity(10);
        for i in 0..10 {
            let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
            let rad = if i % 2 == 0 { r } else { r * 0.44 };
            pts.push(c.pos(cx + angle.cos() * rad, cy + angle.sin() * rad));
        }
        if filled {
            let center = c.pos(cx, cy);
            let mut mesh = egui::Mesh::default();
            let c_idx = mesh.vertices.len() as u32;
            mesh.colored_vertex(center, col);
            for &p in &pts {
                mesh.colored_vertex(p, col);
            }
            for i in 0..10u32 {
                let next = (i + 1) % 10;
                mesh.add_triangle(c_idx, c_idx + 1 + i, c_idx + 1 + next);
            }
            c.painter.add(egui::Shape::mesh(mesh));
        } else {
            pts.push(pts[0]);
            c.painter.add(egui::Shape::line(pts, egui::Stroke::new(1.15 * c.s, col)));
        }
    }

    /// 绘制 Fly-Island 风格剪贴板小图标 `📋`
    fn draw_fly_clip_row_icon(c: &Card, cx: f32, cy: f32, col: Color32) {
        c.stroke(cx - 4.6, cy - 5.2, 9.2, 10.8, 1.8, 1.15, col);
        c.fill(cx - 2.4, cy - 6.2, 4.8, 2.2, 0.9, col);
        c.seg((cx - 2.4, cy - 1.2), (cx + 2.4, cy - 1.2), 1.0, col);
        c.seg((cx - 2.4, cy + 1.4), (cx + 2.4, cy + 1.4), 1.0, col);
        c.seg((cx - 2.4, cy + 3.6), (cx + 0.8, cy + 3.6), 1.0, col);
    }

    /// 完美移植 flyl1u/fly-island 剪贴板独立页面 UI（图一 image_fd8cd9.png）：
    /// - 顶栏：左侧 `📋 剪贴板历史  N  ★ M`，右侧 `⌨ Ctrl+Shift+V` + `🗑` 清空按钮
    /// - 次栏：左侧 `全部` / `收藏` 选项卡（带底边指示线），右侧圆角搜索框 `🔍 搜索内容或备注`
    /// - 列表：平滑滚动列表（`📋` 图标 + 单行内容 + `✎ 备注` + `★` 收藏按钮 + 细分割线）
    /// [MoFeng2223/BrimDeck 移植] 图文混合剪贴板面板（需求 6a：支持保存之前复制的文字与图片、图片缩略图预览、链接/代码/颜色专属卡片样式，点击一键再次粘贴）：
    /// 剪贴板图片后台 OCR 异步回传队列：`(ocr_and_translate, Result<识别文本, 错误文案>)`
    pub(crate) fn clip_ocr_results() -> &'static std::sync::Mutex<Vec<(bool, Result<String, String>)>> {
        static Q: std::sync::OnceLock<std::sync::Mutex<Vec<(bool, Result<String, String>)>>> =
            std::sync::OnceLock::new();
        Q.get_or_init(|| std::sync::Mutex::new(Vec::new()))
    }

    fn draw_brimdeck_clipboard_ui(&mut self, c: &Card, items: &[crate::clipboard::Clip]) {
        // 消费后台 WinRT 离线 OCR 完成结果（永不阻塞 UI 线程）
        let completed_ocr: Vec<(bool, Result<String, String>)> = Self::clip_ocr_results()
            .lock()
            .map(|mut g| g.drain(..).collect())
            .unwrap_or_default();
        for (to_translate, res) in completed_ocr {
            match res {
                Ok(text) => {
                    if !crate::clipboard::copy_history(&text) {
                        c.ui.ctx().copy_text(text.clone());
                    }
                    self.clipboard.record(&text);
                    if to_translate {
                        crate::translation::on_island_open_with_clipboard(text);
                        crate::translation::trigger_translate();
                        let order = self.active_page_order();
                        self.navigate_to_page_in(11, &order);
                    } else {
                        self.say("离线 OCR 已识别并复制文字");
                    }
                }
                Err(err) => {
                    self.say(format!("OCR：{err}"));
                }
            }
        }

        let c_shifted = c.shifted(0.0, if cfg!(test) { 0.0 } else { 8.0 });
        let c = &c_shifted;
        let cfg = crate::auralsle_ai_status::config::get();
        let acc = crate::auralsle_ai_status::plugins::active_accent_color();
        let filter_tab = cfg.clip_filter_tab % 6;

        // 1) 独立次顶栏（已在 render_page 下移避让状态栏，位于日期时间正下方 y=32..50，绝不遮挡顶栏日期时间）：
        // 左侧显示记录统计，右侧排列 [+ 演示图片 / + 存为模板] [⚡ 一键粘贴] [清空]
        let total_n = items.len();
        let starred_n = items.iter().filter(|it| it.pinned).count();
        Self::draw_fly_clip_row_icon(c, 44.0, 10.8, Color32::from_gray(210));
        c.text(
            54.0,
            14.2,
            &format!("共 {total_n} 条 · ★ {starred_n}"),
            9.2,
            W::Semibold,
            Color32::from_gray(182),
            H::Left,
        );

        let auto_p = cfg.clipboard_auto_paste;
        let ap_lbl = if auto_p { "⚡ 一键粘贴" } else { "仅复制" };
        let mid_btn_lbl = if filter_tab == 5 { "＋ 存为模板" } else { "＋ 演示图片" };
        let clr_w = (c.text_w("清空", 7.8, W::Semibold) + 14.0).clamp(38.0, 62.0);
        let ap_w = (c.text_w(ap_lbl, 7.8, W::Semibold) + 14.0).clamp(54.0, 92.0);
        let img_w = (c.text_w(mid_btn_lbl, 7.8, W::Semibold) + 14.0).clamp(54.0, 90.0);
        let clr_x = 378.0 - clr_w;
        let ap_x = clr_x - 4.0 - ap_w;
        let img_x = (ap_x - 4.0 - img_w).max(162.0);
        let img_w = (ap_x - 4.0 - img_x).max(46.0);

        let (img_r, img_c) = capsule(c, img_x, 2.0, img_w, 17.5, "bd-clip-demo-img", theme::BTN, theme::BTN_HOVER);
        img_c.text(img_x + img_w * 0.5, 13.8, &img_c.fit(mid_btn_lbl, 7.8, W::Semibold, img_w - 8.0), 7.8, W::Semibold, Color32::from_rgb(125, 211, 252), H::Center);
        let mid_tip = if filter_tab == 5 {
            "将最近一条普通文本剪贴板内容快捷保存为可复用模板片段"
        } else {
            "向剪贴板历史插入一张高分辨率演示图片，体验 BrimDeck 图片卡片与一键粘贴"
        };
        if img_r.on_hover_text(crate::locale::tx(mid_tip)).clicked() {
            if filter_tab == 5 {
                let latest = items.iter().find(|it| {
                    it.secret_kind.is_none()
                        && !crate::clipboard::is_image_clip(&it.text)
                        && !it.text.trim().is_empty()
                });
                if let Some(clip) = latest {
                    let preview = crate::clipboard::preview(&clip.text);
                    let title: String = preview.chars().take(12).collect();
                    match crate::clipboard::add_snippet(&title, "", &clip.text) {
                        Ok(_) => self.say("已将最近文本存入模板片段"),
                        Err(err) => self.say(err),
                    }
                } else {
                    self.say("暂无可用的普通文本记录可存为模板");
                }
            } else if crate::clipboard::insert_demo_image_clip(&self.clipboard).is_some() {
                self.say("已添加演示图片至剪贴板面板");
            }
        }

        let (ap_r, ap_c) = capsule(
            c,
            ap_x,
            2.0,
            ap_w,
            17.5,
            "bd-clip-autopaste",
            if auto_p { Color32::from_rgba_unmultiplied(16, 185, 129, 52) } else { theme::BTN },
            theme::BTN_HOVER,
        );
        ap_c.text(
            ap_x + ap_w * 0.5,
            13.8,
            &ap_c.fit(ap_lbl, 7.8, W::Semibold, ap_w - 8.0),
            7.8,
            W::Semibold,
            if auto_p { Color32::from_rgb(110, 231, 183) } else { theme::GRAY },
            H::Center,
        );
        if ap_r.on_hover_text(crate::locale::tx("开启后：点击任意文字或图片卡片即刻写回系统剪贴板并自动向当前工作窗口发送 Ctrl+V 粘贴")).clicked() {
            crate::auralsle_ai_status::config::update(|c_mut| c_mut.clipboard_auto_paste = !auto_p);
        }

        let (clr_r, clr_c) = capsule(c, clr_x, 2.0, clr_w, 17.5, "bd-clip-clear", Color32::from_rgba_unmultiplied(239, 68, 68, 38), Color32::from_rgba_unmultiplied(239, 68, 68, 72));
        clr_c.text(clr_x + clr_w * 0.5, 13.8, &clr_c.fit("清空", 7.8, W::Semibold, clr_w - 8.0), 7.8, W::Semibold, Color32::from_rgb(252, 165, 165), H::Center);
        if clr_r.on_hover_text(crate::locale::tx("清空未固定的剪贴板历史")).clicked() {
            self.clipboard.lock().clear_recent();
            self.say("已清空未固定的剪贴板记录");
        }

        // 2) 次栏 (y = 26..48)：BrimDeck 分类胶囊栏 (`全部` / `收藏` / `图片` / `链接` / `代码` / `模板`)
        let cats = [
            (0u8, "全部"),
            (1u8, "收藏"),
            (2u8, "图片"),
            (3u8, "链接"),
            (4u8, "代码"),
            (5u8, "模板"),
        ];
        let ctx_anim = c.ui.ctx().clone();
        let cgap = 2.0_f32;
        let max_track_inner = 198.0_f32;
        let mut raw_ws: [f32; 6] = [32.0; 6];
        for (idx, &(_, lbl)) in cats.iter().enumerate() {
            raw_ws[idx] = (c.text_w(lbl, 8.2, W::Bold) + 8.0).max(24.0);
        }
        let sum_raw: f32 = raw_ws.iter().sum::<f32>() + 5.0 * cgap;
        if sum_raw > max_track_inner {
            let scale = (max_track_inner - 5.0 * cgap) / raw_ws.iter().sum::<f32>().max(1.0);
            for w in &mut raw_ws {
                *w = (*w * scale).max(22.0);
            }
        }
        let mut cat_xs: [f32; 6] = [38.0; 6];
        let mut cur_cx = 38.0_f32;
        for idx in 0..6 {
            cat_xs[idx] = cur_cx;
            cur_cx += raw_ws[idx] + cgap;
        }
        let total_inner_w = (cur_cx - cgap - 38.0).max(120.0);
        let target_slide_x = cat_xs[filter_tab as usize];
        let target_slide_w = raw_ws[filter_tab as usize];
        let slide_x = ctx_anim.animate_value_with_time(egui::Id::new("bd-cat-slide-x"), target_slide_x, 0.18);
        let slide_w = ctx_anim.animate_value_with_time(egui::Id::new("bd-cat-slide-w"), target_slide_w, 0.18);
        if (slide_x - target_slide_x).abs() > 0.2 || (slide_w - target_slide_w).abs() > 0.2 {
            ctx_anim.request_repaint();
        }
        // 统一轨道槽 + 丝滑滑动高亮胶囊
        c.fill(36.0, 24.5, total_inner_w + 4.0, 23.0, 7.5, Color32::from_white_alpha(9));
        c.fill(slide_x, 26.0, slide_w, 20.0, 6.0, acc.gamma_multiply(0.32));
        c.stroke(slide_x, 26.0, slide_w, 20.0, 6.0, 0.95, acc);
        c.fill(slide_x + 6.0, 44.2, (slide_w - 12.0).max(8.0), 1.6, 0.8, theme::WHITE);

        for (idx, (cat_id, cat_lbl)) in cats.into_iter().enumerate() {
            let cx_cat = cat_xs[idx];
            let cw = raw_ws[idx];
            let sel = filter_tab == cat_id;
            let sel_t = ctx_anim.animate_bool_with_time(egui::Id::new(("bd-cat-sel-t", cat_id)), sel, 0.16);
            let hit = c.hit(cx_cat, 26.0, cw, 20.0, ("bd-cat-pill", cat_id));
            let (hov, _) = c.hover_t(&hit);
            if hov > 0.01 && !sel {
                c.fill(cx_cat, 26.0, cw, 20.0, 6.0, Color32::from_white_alpha((16.0 * hov) as u8));
            }
            let txt_col = mix(Color32::from_gray(168), theme::WHITE, sel_t.max(hov * 0.6));
            let base_fs = 8.4 + sel_t * 0.35;
            let wt = if sel_t > 0.5 { W::Bold } else { W::Semibold };
            let avail_w = (cw - 6.0).max(16.0);
            let tw = c.text_w(cat_lbl, base_fs, wt);
            let fs = if tw > avail_w && tw > 1.0 { (base_fs * (avail_w / tw)).clamp(7.0, base_fs) } else { base_fs };
            c.text(
                cx_cat + cw * 0.5,
                39.4 - sel_t * 0.4,
                &c.fit(cat_lbl, fs, wt, avail_w),
                fs,
                wt,
                txt_col,
                H::Center,
            );
            if hit.clicked() && !sel {
                crate::auralsle_ai_status::config::update(|c_mut| c_mut.clip_filter_tab = cat_id);
            }
        }

        // 右侧紧凑搜索框 (x = 240..380, y = 26..46)
        c.fill(240.0, 26.0, 140.0, 20.0, 6.0, Color32::from_white_alpha(10));
        c.ring(249.5, 35.5, 3.2, 1.0, Color32::from_gray(150));
        c.seg((252.0, 38.0), (254.2, 40.2), 1.0, Color32::from_gray(150));
        if c.live {
            let mut q = cfg.clip_search_query.clone();
            let srect = c.rect(258.0, 28.0, 118.0, 16.0);
            let mut sui = egui::Ui::new(
                c.ui.ctx().clone(),
                egui::Id::new(("bd-clip-search", c.live)),
                egui::UiBuilder::new()
                    .max_rect(srect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .layer_id(c.painter.layer_id())
                    .style(c.ui.style().clone()),
            );
            sui.set_clip_rect(srect.expand2(egui::vec2(2.0, 2.0)).intersect(c.painter.clip_rect()));
            sui.set_opacity(c.painter.opacity());
            sui.visuals_mut().text_cursor.blink = true;
            sui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.6_f32, theme::WHITE);
            let resp = sui.add(
                egui::TextEdit::singleline(&mut q)
                    .id(egui::Id::new("bd-clip-search-in"))
                    .frame(false)
                    .margin(egui::Margin::symmetric(2, 0))
                    .text_color(theme::WHITE)
                    .font(theme::font(9.5, W::Regular))
                    .desired_width(srect.width()),
            );
            crate::bencho_ui::draw_label_input_chrome_ex(
                &c.painter,
                c.ui.ctx(),
                resp.id,
                c.rect(240.0, 26.0, 140.0, 20.0),
                "搜索文字/图片",
                resp.has_focus(),
                !q.is_empty(),
                6.0,
                true,
                9.2 * c.s,
                None,
                19.0 * c.s,
                4.0 * c.s,
            );
            if resp.clicked() || resp.gained_focus() {
                self.pending.push(Cmd::Focus);
            }
            if resp.has_focus() || resp.clicked() {
                self.inline_input_focused = true;
            }
            if q != cfg.clip_search_query {
                let nq = q.clone();
                crate::auralsle_ai_status::config::update(|c_mut| c_mut.clip_search_query = nq);
            }
        }

        // 3) 过滤并分类条目（识别：敏感凭据 / 图片 / 链接 / 颜色 / 代码 / 文本；或切至「模板」分栏）
        let q_low = cfg.clip_search_query.trim().to_lowercase();
        let tab_inset = if !cfg!(test) && crate::auralsle_ai_status::config::get().bottom_tabs_active() {
            8.0
        } else {
            0.0
        };
        let box_bottom = ((self.h.pos / c.s) - 30.0 - 18.0 - tab_inset).max(182.0);
        let box_h = (box_bottom - 54.0).max(128.0);
        let clip_pal = crate::theme::IslandSurfacePalette::dark();

        if filter_tab == 5 {
            let snips = crate::clipboard::snippets_snapshot();
            let filtered_snips: Vec<crate::clipboard::Snippet> = snips
                .into_iter()
                .filter(|s| {
                    q_low.is_empty()
                        || s.title.to_lowercase().contains(&q_low)
                        || s.trigger.to_lowercase().contains(&q_low)
                        || s.body.to_lowercase().contains(&q_low)
                })
                .collect();
            if filtered_snips.is_empty() {
                c.fill(36.0, 54.0, 344.0, box_h, 11.0, clip_pal.card_bg);
                c.stroke(36.0, 54.0, 344.0, box_h, 11.0, 0.8, clip_pal.card_border);
                let mid_y = 54.0 + box_h * 0.5;
                c.centered_text(208.0, mid_y - 10.0, "暂无匹配的模板片段", 10.5, W::Semibold, clip_pal.text_secondary, H::Center);
                c.centered_text(208.0, mid_y + 10.0, "可点上方「＋ 存为模板」或在 设置 › 待办与置物 管理常用模板", 9.0, W::Regular, clip_pal.text_muted, H::Center);
                return;
            }
            let list_rect = Rect::from_min_max(Pos2::new(36.0, 54.0), Pos2::new(380.0, box_bottom));
            let row_h = 47.0_f32;
            let row_count = (filtered_snips.len() + 1) / 2;
            let clip_viewport_rect = c.rect(list_rect.left(), list_rect.top(), list_rect.width(), list_rect.height());
            let mut content = egui::Ui::new(
                c.ui.ctx().clone(),
                egui::Id::new(("bd-snip-grid", c.live)),
                egui::UiBuilder::new()
                    .max_rect(clip_viewport_rect)
                    .layer_id(c.painter.layer_id())
                    .style(c.ui.style().clone()),
            );
            content.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
            content.set_clip_rect(clip_viewport_rect.intersect(c.painter.clip_rect()));
            content.set_opacity(c.painter.opacity());
            if !c.live {
                content.disable();
            }
            content.spacing_mut().item_spacing.y = 0.0;
            let mut paste_snip: Option<crate::clipboard::Snippet> = None;
            let mut remove_id: Option<String> = None;
            let _ = egui::ScrollArea::vertical()
                .id_salt(("bd-snip-scroll", c.live))
                .max_height(list_rect.height() * c.s)
                .auto_shrink([false, false])
                .show_rows(&mut content, row_h * c.s, row_count, |ui, range| {
                    let vp_r = ui.clip_rect();
                    for r_idx in range {
                        let total_w = list_rect.width() - 14.0;
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w * c.s, row_h * c.s), egui::Sense::hover());
                        let edge_vis = Self::scroll_row_edge_alpha(rect, vp_r, c.s);
                        if edge_vis <= 0.02 {
                            continue;
                        }
                        let mut rc = Card::new(ui, rect.min, ui.clip_rect()).faded(edge_vis);
                        rc.s = c.s;
                        rc.live = c.live && edge_vis > 0.25;
                        let card_w = (total_w - 6.0) * 0.5;
                        let card_h = row_h - 5.0;
                        for col_i in 0..2 {
                            let idx = r_idx * 2 + col_i;
                            let Some(snip) = filtered_snips.get(idx) else { continue };
                            let cx = col_i as f32 * (card_w + 6.0);
                            let cy = 1.5_f32;
                            let hit = rc.hit(cx, cy, card_w, card_h, ("bd-snip-card", idx));
                            let card_rect = rc.rect(cx, cy, card_w, card_h);
                            let hov = hit.hovered()
                                || ui.input(|i| i.pointer.hover_pos().is_some_and(|p| card_rect.contains(p)));
                            let col = Color32::from_rgb(52, 211, 153);
                            rc.fill(cx, cy, card_w, card_h, 8.5, if hov { clip_pal.card_hover } else { clip_pal.card_bg });
                            rc.stroke(cx, cy, card_w, card_h, 8.5, 0.9, if hov { col.gamma_multiply(0.85) } else { clip_pal.card_border });
                            rc.fill(cx + 2.2, cy + 7.0, 2.2, card_h - 14.0, 1.1, col);
                            let hdr_cy = cy + 9.8;
                            rc.fill(cx + 8.0, cy + 4.0, 24.0, 11.6, 4.0, col.gamma_multiply(0.22));
                            rc.centered_text(cx + 20.0, hdr_cy, "模板", 7.2, W::Bold, col, H::Center);
                            rc.centered_text(cx + 36.0, hdr_cy, &rc.fit(&snip.trigger, 7.2, W::Regular, 56.0), 7.2, W::Regular, clip_pal.text_muted, H::Left);
                            if hov {
                                let del_hit = rc.hit(cx + card_w - 17.5, cy + 2.5, 14.5, 14.5, ("bd-snip-del", &snip.id))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                rc.centered_text(cx + card_w - 10.0, hdr_cy, "×", 10.0, W::Bold, if del_hit.hovered() { Color32::from_rgb(248, 113, 113) } else { clip_pal.text_muted }, H::Center);
                                if del_hit.clicked() {
                                    remove_id = Some(snip.id.clone());
                                }
                            }
                            let latest_clip = items.first().map(|it| it.text.as_str()).unwrap_or("");
                            let expanded_preview = crate::clipboard::preview(&crate::clipboard::expand_snippet_with_clipboard(&snip.body, chrono::Local::now(), latest_clip));
                            rc.text(cx + 8.0, cy + 27.0, &rc.fit(&snip.title, 8.8, W::Bold, card_w - 14.0), 8.8, W::Bold, clip_pal.text_primary, H::Left);
                            rc.text(cx + 8.0, cy + 38.2, &rc.fit(&expanded_preview, 7.6, W::Regular, card_w - 14.0), 7.6, W::Regular, clip_pal.text_muted, H::Left);
                            if hit.clicked() && remove_id.is_none() {
                                paste_snip = Some(snip.clone());
                            }
                        }
                    }
                });
            c.seg((38.0, 53.0), (381.0, 53.0), 0.6, clip_pal.divider);
            if let Some(id) = remove_id {
                crate::clipboard::remove_snippet(&id);
                self.say("已删除模板片段");
            } else if let Some(snip) = paste_snip {
                let latest_clip = items.first().map(|it| it.text.as_str()).unwrap_or("");
                let expanded = crate::clipboard::expand_snippet_with_clipboard(&snip.body, chrono::Local::now(), latest_clip);
                c.ui.ctx().memory_mut(|m| m.surrender_focus(egui::Id::new("bd-clip-search-in")));
                self.inline_input_focused = false;
                crate::clipboard::paste_clip_to_active_window(c.ui.ctx(), &expanded, auto_p);
                self.apply_clipboard_post_paste_mode(auto_p, false);
            }
            return;
        }

        let classify = |clip: &crate::clipboard::Clip| -> u8 {
            if clip.secret_kind.is_some() {
                return 6; // 敏感凭据
            }
            let t = clip.text.trim();
            if crate::clipboard::is_image_clip(t) {
                2 // 图片
            } else if t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.") {
                3 // 链接
            } else if t.starts_with('#') && (t.len() == 7 || t.len() == 9) && t[1..].chars().all(|ch| ch.is_ascii_hexdigit()) {
                5 // 颜色色值
            } else if t.contains("fn ") || t.contains("let ") || t.contains("const ") || t.contains("import ") || t.contains('{') || t.starts_with("cargo ") || t.starts_with("git ") || t.starts_with("npm ") || t.starts_with("pnpm ") {
                4 // 代码/命令
            } else {
                0 // 文本
            }
        };

        let filtered: Vec<(usize, &crate::clipboard::Clip, u8)> = items
            .iter()
            .enumerate()
            .filter_map(|(idx, clip)| {
                let kind = classify(clip);
                match filter_tab {
                    1 if !clip.pinned => return None,
                    2 if kind != 2 => return None,
                    3 if kind != 3 => return None,
                    4 if kind != 4 => return None,
                    _ => {}
                }
                if !q_low.is_empty() && (clip.secret_kind.is_some() || !clip.text.to_lowercase().contains(&q_low)) {
                    return None;
                }
                Some((idx, clip, kind))
            })
            .collect();
        if filtered.is_empty() {
            c.fill(36.0, 54.0, 344.0, box_h, 11.0, clip_pal.card_bg);
            c.stroke(36.0, 54.0, 344.0, box_h, 11.0, 0.8, clip_pal.card_border);
            let empty_msg = match filter_tab {
                2 => "暂无复制的图片记录 · 可复制任意截图或点击上方「＋ 演示图片」",
                3 => "暂无复制的网页链接",
                4 => "暂无复制的代码或终端命令",
                1 => "暂无星标收藏的剪贴板记录",
                _ => "暂无匹配的剪贴板历史",
            };
            let mid_y = 54.0 + box_h * 0.5;
            c.centered_text(208.0, mid_y - 10.0, empty_msg, 10.5, W::Semibold, Color32::from_gray(175), H::Center);
            c.centered_text(208.0, mid_y + 10.0, "复制文字或图片后自动保存至此，点击任意卡片即可一键再次粘贴", 9.0, W::Regular, Color32::from_gray(130), H::Center);
            return;
        }

        // [需求 11 · React Bits AnimatedList 分类切换流光入场动画]
        let bd_sw_id = egui::Id::new("bd-clip-last-tab");
        let bd_at_id = egui::Id::new("bd-clip-sw-at");
        let last_bd_tab = ctx_anim.data(|d| d.get_temp::<u8>(bd_sw_id)).unwrap_or(filter_tab);
        if last_bd_tab != filter_tab {
            let now_s = self.t;
            ctx_anim.data_mut(|d| {
                d.insert_temp(bd_sw_id, filter_tab);
                d.insert_temp(bd_at_id, now_s);
            });
        }
        let bd_sw_at = ctx_anim.data(|d| d.get_temp::<f64>(bd_at_id)).unwrap_or(0.0);
        let bd_enter_t = if bd_sw_at <= 0.0 {
            1.0_f32
        } else {
            let el = ((self.t - bd_sw_at) as f32 / 0.22).clamp(0.0, 1.0);
            if el < 0.995 {
                ctx_anim.request_repaint();
            }
            1.0 - (1.0 - el).powi(3)
        };

        // 4) BrimDeck 双列 Bento 图文混合卡片流（左右严格对齐上方筛选轨与搜索框 x = 36..380，底边紧贴指示点上方安全区）
        let list_bottom = box_bottom;
        let list_rect = Rect::from_min_max(Pos2::new(36.0, 54.0), Pos2::new(380.0, list_bottom));
        let row_h = 47.0_f32;
        let row_count = (filtered.len() + 1) / 2;
        let mut clicked_action: Option<(usize, u8)> = None; // 0 = 一键粘贴, 1 = 收藏, 2 = 删除
        let clip_viewport_rect = c.rect(list_rect.left(), list_rect.top(), list_rect.width(), list_rect.height());

        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("bd-clip-grid", filter_tab, c.live)),
            egui::UiBuilder::new()
                .max_rect(clip_viewport_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
        content.set_clip_rect(clip_viewport_rect.intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        content.spacing_mut().item_spacing.y = 0.0;
        content.spacing_mut().scroll.floating = false;
        content.spacing_mut().scroll.bar_width = 4.0 * c.s;
        content.spacing_mut().scroll.bar_inner_margin = 4.0 * c.s;
        content.spacing_mut().scroll.bar_outer_margin = 2.0 * c.s;
        content.spacing_mut().scroll.foreground_color = false;

        let _ = egui::ScrollArea::vertical()
            .id_salt(("bd-clip-scroll", filter_tab, c.live))
            .max_height(list_rect.height() * c.s)
            .auto_shrink([false, false])
            .show_rows(&mut content, row_h * c.s, row_count, |ui, range| {
                let vp_r = ui.clip_rect();
                for r_idx in range {
                    let total_w = list_rect.width() - 14.0;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w * c.s, row_h * c.s), egui::Sense::hover());
                    let edge_vis = Self::scroll_row_edge_alpha(rect, vp_r, c.s);
                    if edge_vis <= 0.02 {
                        continue;
                    }
                    let stagger = ((r_idx.min(4) as f32) * 0.065).min(0.28);
                    let r_ease = ((bd_enter_t - stagger) / (1.0 - stagger).max(0.25)).clamp(0.0, 1.0);
                    let r_ease = 1.0 - (1.0 - r_ease).powi(3);
                    let y_lift = (1.0 - r_ease) * 7.5 * c.s;
                    let mut rc = Card::new(ui, rect.min + egui::vec2(0.0, y_lift), ui.clip_rect()).faded((0.28 + 0.72 * r_ease) * edge_vis);
                    rc.s = c.s;
                    rc.live = c.live && edge_vis > 0.25;
                    let _ = r_idx;

                    let card_w = (total_w - 6.0) * 0.5;
                    let card_h = row_h - 5.0;
                    for col_i in 0..2 {
                        let item_pos = r_idx * 2 + col_i;
                        let Some(&(orig_idx, clip, kind)) = filtered.get(item_pos) else { continue };
                        let cx = col_i as f32 * (card_w + 6.0);
                        let cy = 1.5_f32;

                        let hit = rc.hit(cx, cy, card_w, card_h, ("bd-clip-card", orig_idx));
                        // 同时按卡片矩形命中判断悬停，彻底避免鼠标移到子按钮（→架 / 译 / 星标）时因焦点转移触发闪屏
                        let card_rect = rc.rect(cx, cy, card_w, card_h);
                        let hov = hit.hovered()
                            || ui.input(|i| i.pointer.hover_pos().is_some_and(|p| card_rect.contains(p)));
                        let (type_badge, type_col) = match kind {
                            2 => ("图片", Color32::from_rgb(56, 189, 248)),
                            3 => ("链接", Color32::from_rgb(52, 211, 153)),
                            4 => ("代码", Color32::from_rgb(168, 85, 247)),
                            5 => ("颜色", Color32::from_rgb(244, 114, 182)),
                            6 => ("密盾", Color32::from_rgb(245, 158, 11)),
                            _ => ("文本", Color32::from_rgb(161, 161, 170)),
                        };

                        let bg = if hov {
                            clip_pal.card_hover
                        } else {
                            clip_pal.card_bg
                        };
                        let border = if hov {
                            type_col.gamma_multiply(0.85)
                        } else {
                            Color32::from_white_alpha(20)
                        };
                        rc.fill(cx, cy, card_w, card_h, 8.5, bg);
                        rc.stroke(cx, cy, card_w, card_h, 8.5, 0.9, border);
                        rc.fill(cx + 2.2, cy + 7.0, 2.2, card_h - 14.0, 1.1, type_col);

                        // 卡片顶栏：类型胶囊 + 时间/倒计时 + 悬停紧凑操作胶囊 + 右上角星标
                        let hdr_cy = cy + 9.8;
                        rc.fill(cx + 8.0, cy + 4.0, 24.0, 11.6, 4.0, type_col.gamma_multiply(0.22));
                        rc.centered_text(cx + 20.0, hdr_cy, type_badge, 7.2, W::Bold, type_col, H::Center);
                        if !(hov && kind == 2) {
                            let time_lbl = if let Some(rem) = clip.remaining_secret_secs(std::time::Instant::now()) {
                                format!("{rem}s")
                            } else {
                                clip.at.clone()
                            };
                            let time_col = if clip.secret_kind.is_some() {
                                Color32::from_rgb(251, 191, 36)
                            } else {
                                Color32::from_gray(142)
                            };
                            rc.centered_text(cx + 36.0, hdr_cy, &time_lbl, 7.2, W::Regular, time_col, H::Left);
                        }
                        let mut smart_act: Option<u8> = None;
                        if hov {
                            let act_lbl = if auto_p { "粘贴" } else { "复制" };
                            let act_w = 24.0_f32;
                            let act_x = cx + card_w - 19.0 - act_w;
                            let act_hit = rc.hit(act_x, cy + 3.0, act_w, 13.6, ("bd-smart-paste", orig_idx))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            let act_bg = if act_hit.hovered() {
                                type_col.gamma_multiply(0.42)
                            } else {
                                type_col.gamma_multiply(0.22)
                            };
                            rc.fill(act_x, cy + 4.0, act_w, 11.6, 4.0, act_bg);
                            rc.centered_text(act_x + act_w * 0.5, hdr_cy, act_lbl, 7.0, W::Bold, type_col, H::Center);
                            if act_hit.clicked() {
                                smart_act = Some(0);
                            }
                            if kind == 2 {
                                let sh_w = 16.0_f32;
                                let sh_x = act_x - 3.0 - sh_w;
                                let sh_hit = rc.hit(sh_x, cy + 3.0, sh_w, 13.6, ("bd-smart-shelf", orig_idx))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(crate::locale::tx("存入文件置物架"));
                                let sh_a = if sh_hit.hovered() { 96 } else { 54 };
                                rc.fill(sh_x, cy + 4.0, sh_w, 11.6, 4.0, Color32::from_rgba_unmultiplied(168, 85, 247, sh_a));
                                rc.centered_text(sh_x + sh_w * 0.5, hdr_cy, "架", 7.0, W::Bold, Color32::from_rgb(216, 180, 254), H::Center);
                                if sh_hit.clicked() {
                                    smart_act = Some(3);
                                }

                                let otr_w = 24.0_f32;
                                let otr_x = sh_x - 3.0 - otr_w;
                                let otr_hit = rc.hit(otr_x, cy + 3.0, otr_w, 13.6, ("bd-smart-ocr-tr", orig_idx))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(crate::locale::tx("离线 OCR 识别并发送到翻译页"));
                                let otr_a = if otr_hit.hovered() { 96 } else { 54 };
                                rc.fill(otr_x, cy + 4.0, otr_w, 11.6, 4.0, Color32::from_rgba_unmultiplied(56, 189, 248, otr_a));
                                rc.centered_text(otr_x + otr_w * 0.5, hdr_cy, "OCR译", 6.6, W::Bold, Color32::from_rgb(125, 211, 252), H::Center);
                                if otr_hit.clicked() {
                                    smart_act = Some(6);
                                }

                                let ocr_w = 22.0_f32;
                                let ocr_x = otr_x - 3.0 - ocr_w;
                                let ocr_hit = rc.hit(ocr_x, cy + 3.0, ocr_w, 13.6, ("bd-smart-ocr", orig_idx))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(crate::locale::tx("使用 Windows 离线 OCR 提取图片文字"));
                                let ocr_a = if ocr_hit.hovered() { 96 } else { 54 };
                                rc.fill(ocr_x, cy + 4.0, ocr_w, 11.6, 4.0, Color32::from_rgba_unmultiplied(16, 185, 129, ocr_a));
                                rc.centered_text(ocr_x + ocr_w * 0.5, hdr_cy, "OCR", 6.8, W::Bold, Color32::from_rgb(110, 231, 183), H::Center);
                                if ocr_hit.clicked() {
                                    smart_act = Some(5);
                                }
                            } else if kind != 5 && kind != 6 {
                                let tr_w = 18.0_f32;
                                let tr_x = act_x - 3.5 - tr_w;
                                let tr_hit = rc.hit(tr_x, cy + 3.0, tr_w, 13.6, ("bd-smart-tr", orig_idx))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let tr_a = if tr_hit.hovered() { 96 } else { 54 };
                                rc.fill(tr_x, cy + 4.0, tr_w, 11.6, 4.0, Color32::from_rgba_unmultiplied(56, 189, 248, tr_a));
                                rc.centered_text(tr_x + tr_w * 0.5, hdr_cy, "译", 7.0, W::Bold, Color32::from_rgb(125, 211, 252), H::Center);
                                if tr_hit.clicked() {
                                    smart_act = Some(4);
                                }
                                if !cfg!(test) && clip.secret_kind.is_none() && crate::lan_share::is_running() {
                                    let ph_w = 18.0_f32;
                                    let ph_x = tr_x - 3.5 - ph_w;
                                    let ph_hit = rc.hit(ph_x, cy + 3.0, ph_w, 13.6, ("bd-smart-phone", orig_idx))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(crate::locale::tx(if kind == 3 { "推送链接到手机打开" } else { "推送到手机" }));
                                    let ph_a = if ph_hit.hovered() { 104 } else { 54 };
                                    rc.fill(ph_x, cy + 4.0, ph_w, 11.6, 4.0, Color32::from_rgba_unmultiplied(16, 185, 129, ph_a));
                                    rc.centered_text(ph_x + ph_w * 0.5, hdr_cy, "↗", 7.6, W::Bold, Color32::from_rgb(110, 231, 183), H::Center);
                                    if ph_hit.clicked() {
                                        smart_act = Some(7);
                                    }
                                }
                            }
                            if kind == 2 && !cfg!(test) && clip.secret_kind.is_none() && crate::lan_share::is_running() {
                                let ph_w = 18.0_f32;
                                let ph_x = act_x - 3.0 - 16.0 - 3.0 - 24.0 - 3.0 - 22.0 - 3.0 - ph_w;
                                let ph_hit = rc.hit(ph_x, cy + 3.0, ph_w, 13.6, ("bd-smart-phone-img", orig_idx))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(crate::locale::tx("推送图片到手机"));
                                let ph_a = if ph_hit.hovered() { 104 } else { 54 };
                                rc.fill(ph_x, cy + 4.0, ph_w, 11.6, 4.0, Color32::from_rgba_unmultiplied(16, 185, 129, ph_a));
                                rc.centered_text(ph_x + ph_w * 0.5, hdr_cy, "↗", 7.6, W::Bold, Color32::from_rgb(110, 231, 183), H::Center);
                                if ph_hit.clicked() {
                                    smart_act = Some(7);
                                }
                            }
                        }

                        let star_hit = rc.hit(cx + card_w - 17.5, cy + 2.5, 15.0, 14.6, ("bd-star", orig_idx))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if kind != 6 && (clip.pinned || hov || star_hit.hovered()) {
                            Self::draw_fly_star_icon(
                                &rc,
                                cx + card_w - 10.0,
                                hdr_cy,
                                4.2,
                                clip.pinned,
                                if clip.pinned { Color32::from_rgb(250, 204, 21) } else { Color32::from_gray(165) },
                            );
                        } else if kind == 6 && hov {
                            rc.centered_text(cx + card_w - 10.0, hdr_cy, "×", 9.6, W::Bold, Color32::from_rgb(248, 113, 113), H::Center);
                        }

                        // 卡片主体：根据条目类型呈现专属视觉样式
                        if kind == 2 {
                            // 图片卡片：左侧渲染真实缩略图纹理 + 右侧分辨率与 PNG 标签
                            if let Some(img_prev) = crate::clipboard::get_clip_image_preview(&clip.text) {
                                let tex_id_key = egui::Id::new(("bd-clip-img-tex", clip.text.as_str()));
                                // [修复切页死锁 Bug]：绝不在 `ctx.data_mut` 写锁闭包内部调用 `ctx.load_texture`（否则会触发 parking_lot::RwLock 同线程重入死锁！）
                                let cached_tex = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(tex_id_key));
                                let tex: egui::TextureHandle = if let Some(t) = cached_tex {
                                    t
                                } else {
                                    let loaded = ui.ctx().load_texture(
                                        format!("bd-clip-thumb-{:x}", egui::Id::new(clip.text.as_str()).value()),
                                        img_prev.thumb.clone(),
                                        egui::TextureOptions::LINEAR,
                                    );
                                    ui.ctx().data_mut(|d| d.insert_temp(tex_id_key, loaded.clone()));
                                    loaded
                                };
                                let thumb_r = rc.rect(cx + 8.0, cy + 19.0, 46.0, 21.0);
                                let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                                rc.painter.add(
                                    egui::epaint::RectShape::filled(thumb_r, 4.0 * rc.s, Color32::WHITE)
                                        .with_texture(tex.id(), uv),
                                );
                                rc.stroke(cx + 8.0, cy + 19.0, 46.0, 21.0, 4.0, 0.6, Color32::from_white_alpha(40));
                                rc.text(
                                    cx + 59.0,
                                    cy + 29.0,
                                    &format!("{}×{} PNG", img_prev.width, img_prev.height),
                                    8.4,
                                    W::Bold,
                                    theme::WHITE,
                                    H::Left,
                                );
                                rc.text(cx + 59.0, cy + 38.8, "点击一键粘贴图片", 7.4, W::Regular, Color32::from_gray(165), H::Left);
                            } else {
                                rc.text(cx + 8.0, cy + 33.0, &rc.fit(&clip.text, 8.8, W::Semibold, card_w - 16.0), 8.8, W::Semibold, theme::WHITE, H::Left);
                            }
                        } else if kind == 5 {
                            // 颜色卡片：左侧渲染圆角真实色块 + 右侧 HEX 值
                            let hex = clip.text.trim();
                            let swatch = crate::auralsle_ai_status::plugins::parse_hex_rgba(hex)
                                .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
                                .unwrap_or(type_col);
                            rc.fill(cx + 8.0, cy + 20.0, 32.0, 18.0, 4.5, swatch);
                            rc.stroke(cx + 8.0, cy + 20.0, 32.0, 18.0, 4.5, 0.8, Color32::from_white_alpha(65));
                            rc.text(cx + 46.0, cy + 33.0, &rc.fit(hex, 9.5, W::Bold, card_w - 52.0), 9.5, W::Bold, theme::WHITE, H::Left);
                        } else if let Some(sk) = clip.secret_kind {
                            let masked = crate::clipboard::mask_secret_preview(&clip.text, sk);
                            rc.text(
                                cx + 8.0,
                                cy + 33.0,
                                &rc.fit(&masked, 8.8, W::Semibold, card_w - 14.0),
                                8.8,
                                W::Semibold,
                                Color32::from_rgb(251, 191, 36),
                                H::Left,
                            );
                        } else {
                            let one_line = crate::clipboard::preview(&clip.text);
                            rc.text(
                                cx + 8.0,
                                cy + 33.0,
                                &rc.fit(&one_line, 9.2, W::Semibold, card_w - 14.0),
                                9.2,
                                W::Semibold,
                                if kind == 3 { Color32::from_rgb(125, 211, 252) } else { theme::WHITE },
                                H::Left,
                            );
                        }

                        if let Some(sa) = smart_act {
                            clicked_action = Some((orig_idx, sa));
                        } else if star_hit.clicked() {
                            clicked_action = Some((orig_idx, if kind == 6 { 2 } else { 1 }));
                        } else if hit.secondary_clicked() {
                            clicked_action = Some((orig_idx, 2));
                        } else if hit.clicked() && clicked_action.is_none() {
                            clicked_action = Some((orig_idx, 0));
                        }
                    }
                }
            });

        c.seg((38.0, 53.0), (381.0, 53.0), 0.6, Color32::from_white_alpha(24));

        if let Some((index, act)) = clicked_action {
            let key_txt = items.get(index).map(|c| c.text.clone());
            match act {
                0 => {
                    if let Some(text) = key_txt {
                        c.ui.ctx().memory_mut(|m| m.surrender_focus(egui::Id::new("bd-clip-search-in")));
                        self.inline_input_focused = false;
                        crate::clipboard::paste_clip_to_active_window(c.ui.ctx(), &text, auto_p);
                        self.clip_first = 0;
                        self.apply_clipboard_post_paste_mode(auto_p, false);
                    }
                }
                1 => {
                    let limit = key_txt.is_some_and(|k| {
                        let mut h = self.clipboard.lock();
                        h.position(&k).is_some_and(|p| !h.toggle_pin(p))
                    });
                    if limit {
                        self.say(format!("最多收藏 {} 条", crate::clipboard::MAX_PINNED));
                    }
                }
                3 => {
                    if let Some(txt) = key_txt {
                        if let Some((_, _, path)) = crate::clipboard::parse_image_clip(&txt) {
                            if self.shelf.add(&path).is_ok() {
                                self.say("已存入置物架");
                            }
                        }
                    }
                }
                4 => {
                    if let Some(txt) = key_txt {
                        crate::translation::on_island_open_with_clipboard(txt);
                        crate::translation::trigger_translate();
                        let order = self.active_page_order();
                        self.navigate_to_page_in(11, &order);
                    }
                }
                5 | 6 => {
                    if let Some(txt) = key_txt {
                        if let Some((_, _, path)) = crate::clipboard::parse_image_clip(&txt) {
                            let ctx_bg = c.ui.ctx().clone();
                            let to_tr = act == 6;
                            self.say("正在运行 Windows 离线 OCR…");
                            std::thread::spawn(move || {
                                let res = crate::ocr::recognize_png_file(&path);
                                if let Ok(mut q) = Self::clip_ocr_results().lock() {
                                    q.push((to_tr, res));
                                }
                                ctx_bg.request_repaint();
                            });
                        } else {
                            self.say("无法定位剪贴板图片文件");
                        }
                    }
                }
                7 => {
                    if let Some(txt) = key_txt {
                        if crate::clipboard::is_image_clip(&txt) {
                            if let Some((_, _, path)) = crate::clipboard::parse_image_clip(&txt) {
                                if let Ok(bytes) = std::fs::read(&path) {
                                    crate::lan_share::push_image_clipboard_now(&bytes);
                                    self.say("已推送图片到手机");
                                }
                            }
                        } else if let Some(url) = crate::clipboard::extract_first_url(&txt) {
                            crate::lan_share::push_current_clipboard_now(&txt);
                            crate::lan_share::runtime().enqueue_command("open_url", &url, None);
                            self.say("已推送链接到手机打开");
                        } else {
                            crate::lan_share::push_current_clipboard_now(&txt);
                        }
                    }
                }
                _ => {
                    if let Some(k) = key_txt {
                        let mut h = self.clipboard.lock();
                        if let Some(p) = h.position(&k) { h.remove(p); }
                    }
                }
            }
        }
    }

    /// 参考底部导航栏渐隐规则：按滚动条目进出视口边界的比例与距离平滑衰减透明度和交互权，绝不叠加任何遮罩色条。
    fn scroll_row_edge_alpha(row_rect: Rect, clip_rect: Rect, scale: f32) -> f32 {
        let row_h = row_rect.height().max(1.0);
        let vis_top = row_rect.top().max(clip_rect.top());
        let vis_bot = row_rect.bottom().min(clip_rect.bottom());
        let vis_frac = ((vis_bot - vis_top).max(0.0) / row_h).clamp(0.0, 1.0);
        if vis_frac <= 0.001 {
            return 0.0;
        }
        let cy = row_rect.center().y;
        let edge_dist = (cy - clip_rect.top()).min(clip_rect.bottom() - cy);
        let margin_a = crate::anim::smoothstep(0.0, 26.0 * scale, edge_dist);
        (vis_frac * vis_frac).min(margin_a)
    }

    fn apply_clipboard_post_paste_mode(&mut self, auto_p: bool, compact_msg: bool) {
        let cfg = crate::auralsle_ai_status::config::get();
        if auto_p {
            self.say(if compact_msg { "已复制并自动粘贴" } else { "已一键粘贴到当前窗口" });
        } else {
            self.say("已复制到剪贴板");
        }
        if self.hold_open {
            self.clip_paste_pin_outside = false;
            self.forced_open_until = -10.0;
            self.clip_timed_close_at = -10.0;
            return;
        }
        match cfg.clipboard_close_mode {
            0 => {
                // 方案 1：鼠标离开就收起
                self.clip_paste_pin_outside = false;
                self.forced_open_until = -10.0;
                self.clip_timed_close_at = -10.0;
            }
            2 => {
                // 方案 3：粘贴后 N 秒后收起
                let delay = cfg.clipboard_close_delay_secs.clamp(1, 15) as f64;
                self.clip_paste_pin_outside = false;
                self.forced_open_until = self.t + delay;
                self.clip_timed_close_at = self.t + delay;
            }
            _ => {
                // 方案 2：粘贴后点击空白区域后收起
                self.clip_paste_pin_outside = true;
                self.forced_open_until = -10.0;
                self.clip_timed_close_at = -10.0;
            }
        }
    }

    fn draw_fly_clipboard_message_ui(&mut self, c: &Card, items: &[crate::clipboard::Clip]) {
        let c_shifted = c.shifted(0.0, if cfg!(test) { 0.0 } else { 11.0 });
        let c = &c_shifted;
        let cfg = crate::auralsle_ai_status::config::get();
        let total_n = items.len();
        let starred_n = items.iter().filter(|it| it.pinned).count();

        // 1. 头部信息栏 (y = 30..48): 左侧 `📋 剪贴板历史 5 ★ 1`，右侧 `⌨ Ctrl+Shift+V  🗑`
        Self::draw_fly_clip_row_icon(c, 46.0, 39.5, Color32::from_gray(215));
        let w_title = c.text(56.0, 43.5, "剪贴板历史", 11.8, W::Bold, theme::WHITE, H::Left);
        let cnt_x = 56.0 + w_title + 7.0;
        let w_cnt = c.text(cnt_x, 43.2, &format!("{total_n}"), 10.5, W::Semibold, Color32::from_gray(172), H::Left);
        let star_x = cnt_x + w_cnt + 9.0;
        Self::draw_fly_star_icon(c, star_x, 39.2, 4.4, true, Color32::from_gray(178));
        c.text(star_x + 7.0, 43.2, &format!("{starred_n}"), 10.5, W::Semibold, Color32::from_gray(172), H::Left);

        // 右侧快捷键徽章 `⌨ Ctrl+Shift+V` 与清空垃圾桶按钮 `🗑`
        c.stroke(278.0, 33.5, 11.5, 8.5, 1.6, 1.0, Color32::from_gray(150));
        c.circle(281.2, 36.8, 0.7, Color32::from_gray(150));
        c.circle(283.8, 36.8, 0.7, Color32::from_gray(150));
        c.circle(286.4, 36.8, 0.7, Color32::from_gray(150));
        c.seg((280.8, 39.6), (286.8, 39.6), 0.9, Color32::from_gray(150));
        c.text(293.0, 42.8, "Ctrl+Shift+V", 9.8, W::Regular, Color32::from_gray(168), H::Left);

        let clear_hit = c.hit(358.0, 30.0, 20.0, 19.0, "fly-clip-clear-btn");
        let clear_col = if clear_hit.hovered() { theme::RED } else { Color32::from_gray(168) };
        Self::draw_fly_trash_icon(c, 368.0, 39.2, clear_col);
        if clear_hit.clicked() {
            self.clipboard.lock().clear_recent();
            self.clip_first = 0;
            self.say("已清空未收藏的剪贴板记录");
        }

        // 2. 次栏 (y = 52..76): 左侧 `全部` / `收藏` 选项卡 + 右侧 `🔍 搜索内容或备注` 输入框
        let filter_tab = cfg.clip_filter_tab.min(1);
        for (tab_idx, label, tx) in [(0u8, "全部", 40.0_f32), (1u8, "收藏", 74.0_f32)] {
            let active = filter_tab == tab_idx;
            let tw = c.text_w(label, 11.0, if active { W::Bold } else { W::Regular });
            let hit = c.hit(tx - 2.0, 52.0, tw + 8.0, 24.0, ("fly-clip-tab", tab_idx));
            let tcol = if active {
                theme::WHITE
            } else if hit.hovered() {
                Color32::from_gray(215)
            } else {
                Color32::from_gray(145)
            };
            c.text(tx, 67.5, label, 11.0, if active { W::Bold } else { W::Regular }, tcol, H::Left);
            if active {
                c.fill(tx, 73.5, tw, 2.0, 1.0, theme::WHITE);
            }
            if hit.clicked() && filter_tab != tab_idx {
                crate::auralsle_ai_status::config::update(|c| c.clip_filter_tab = tab_idx);
            }
        }

        // 右侧圆角搜索框 `🔍 搜索内容或备注` (x = 112..378, y = 51..75)
        c.fill(112.0, 51.0, 266.0, 24.0, 6.5, Color32::from_white_alpha(10));
        c.ring(123.5, 62.2, 3.8, 1.15, Color32::from_gray(148));
        c.seg((126.4, 65.1), (129.2, 67.9), 1.2, Color32::from_gray(148));

        if c.live {
            let mut q = cfg.clip_search_query.clone();
            let search_rect = c.rect(134.0, 54.0, 236.0, 18.0);
            let mut search_ui = egui::Ui::new(
                c.ui.ctx().clone(),
                egui::Id::new(("fly-clip-search-ui", c.live)),
                egui::UiBuilder::new()
                    .max_rect(search_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .layer_id(c.painter.layer_id())
                    .style(c.ui.style().clone()),
            );
            search_ui.set_clip_rect(search_rect.expand2(egui::vec2(2.0, 2.0)).intersect(c.painter.clip_rect()));
            search_ui.set_opacity(c.painter.opacity());
            search_ui.visuals_mut().text_cursor.blink = true;
            search_ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.6_f32, theme::WHITE);
            let te = egui::TextEdit::singleline(&mut q)
                .id(egui::Id::new("fly-clip-search-input"))
                .frame(false)
                .margin(egui::Margin::symmetric(2, 0))
                .text_color(theme::WHITE)
                .font(theme::font(10.5, W::Regular))
                .desired_width(search_rect.width());
            let resp = search_ui.add(te);
            crate::bencho_ui::draw_label_input_chrome_ex(
                &c.painter,
                c.ui.ctx(),
                resp.id,
                c.rect(112.0, 51.0, 266.0, 24.0),
                "搜索内容或备注",
                resp.has_focus(),
                !q.is_empty(),
                6.5,
                true,
                10.5 * c.s,
                None,
                22.0 * c.s,
                8.0 * c.s,
            );
            if resp.clicked() || resp.gained_focus() {
                self.pending.push(Cmd::Focus);
            }
            if resp.has_focus() || resp.clicked() {
                self.inline_input_focused = true;
            }
            if q != cfg.clip_search_query {
                let nq = q.clone();
                crate::auralsle_ai_status::config::update(|c| c.clip_search_query = nq);
            }
        } else {
            let hint_str = if cfg.clip_search_query.is_empty() {
                "搜索内容或备注"
            } else {
                cfg.clip_search_query.as_str()
            };
            c.text(134.0, 66.8, hint_str, 10.5, W::Regular, Color32::from_gray(142), H::Left);
        }

        // 3. 过滤列表数据
        let q_low = cfg.clip_search_query.trim().to_lowercase();
        let note_for = |text: &str| -> String {
            for (k, v) in &cfg.clip_notes {
                if k == text && !v.is_empty() {
                    return v.clone();
                }
            }
            let t = text.trim();
            if t.starts_with("http://") || t.starts_with("https://") {
                "官网".to_owned()
            } else if t.starts_with('#') && (t.len() == 7 || t.len() == 9) {
                "色值".to_owned()
            } else if t.starts_with("pnpm ") || t.starts_with("npm ") || t.starts_with("cargo ") || t.starts_with("git ") {
                "命令".to_owned()
            } else {
                String::new()
            }
        };

        let filtered: Vec<(usize, &crate::clipboard::Clip, String)> = items
            .iter()
            .enumerate()
            .filter(|(_, clip)| {
                if filter_tab == 1 && !clip.pinned {
                    return false;
                }
                if !q_low.is_empty() {
                    let n_str = note_for(&clip.text).to_lowercase();
                    if !clip.text.to_lowercase().contains(&q_low) && !n_str.contains(&q_low) {
                        return false;
                    }
                }
                true
            })
            .map(|(idx, clip)| {
                let n_str = note_for(&clip.text);
                (idx, clip, n_str)
            })
            .collect();

        if filtered.is_empty() {
            c.text(209.5, 134.0, if filter_tab == 1 { "暂无收藏的剪贴板记录" } else { "暂无匹配的剪贴板记录" }, 11.5, W::Semibold, Color32::from_gray(165), H::Center);
            c.text(209.5, 152.0, "复制任意文本后将自动收入此处，点击星标 ★ 可永久收藏", 9.8, W::Regular, Color32::from_gray(125), H::Center);
            return;
        }

        let list_bottom = ((self.h.pos / c.s) - 33.0 - 22.0).max(160.0);
        let list_rect = Rect::from_min_max(Pos2::new(38.0, 80.0), Pos2::new(382.0, list_bottom));
        let row_h = 31.0_f32;
        let mut action: Option<(usize, u8, String)> = None; // 0 复制 1 收藏 2 切换备注 3 删除
        let clip_viewport_rect = c.rect(list_rect.left(), list_rect.top(), list_rect.width(), list_rect.height());

        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("fly-clip-v17-list", filter_tab, c.live)),
            egui::UiBuilder::new()
                .max_rect(clip_viewport_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
        content.set_clip_rect(clip_viewport_rect.intersect(c.painter.clip_rect()));
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        content.spacing_mut().item_spacing.y = 0.0;
        content.spacing_mut().scroll.floating = true;
        content.spacing_mut().scroll.bar_width = 4.0 * c.s;
        content.spacing_mut().scroll.floating_width = 4.0 * c.s;
        content.spacing_mut().scroll.bar_outer_margin = 1.0 * c.s;

        let _ = egui::ScrollArea::vertical()
            .id_salt(("fly-clip-v17-scroll", filter_tab, c.live))
            .max_height(list_rect.height() * c.s)
            .auto_shrink([false, false])
            .show_rows(&mut content, row_h * c.s, filtered.len(), |ui, range| {
                let vp_r = ui.clip_rect();
                for row_i in range {
                    let (orig_idx, clip, ref note_tag) = filtered[row_i];
                    let r_w = list_rect.width() - 12.0;
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(r_w * c.s, row_h * c.s), egui::Sense::hover());
                    let edge_vis = Self::scroll_row_edge_alpha(rect, vp_r, c.s);
                    if edge_vis <= 0.02 {
                        continue;
                    }
                    let mut rc = Card::new(ui, rect.min, ui.clip_rect()).faded(edge_vis);
                    rc.s = c.s;
                    rc.live = c.live && edge_vis > 0.25;

                    let hit = rc.hit(0.0, 0.0, r_w, row_h - 1.0, ("fly-clip-r17", orig_idx, clip.at.as_str()));
                    let hovered = hit.hovered();
                    if hovered {
                        rc.fill(0.0, 1.0, r_w, row_h - 2.0, 6.0, Color32::from_white_alpha(12));
                    }

                    // 左侧 `📋` 图标
                    Self::draw_fly_clip_row_icon(&rc, 11.0, row_h * 0.5, Color32::from_gray(165));

                    // 右侧备注 `✎ 官网` 与星标 `★`
                    let star_hit = rc.hit(r_w - 24.0, 4.0, 20.0, row_h - 8.0, ("fly-clip-star", orig_idx));
                    let star_col = if clip.pinned {
                        theme::WHITE
                    } else if star_hit.hovered() {
                        Color32::from_gray(220)
                    } else {
                        Color32::from_gray(115)
                    };
                    if clip.pinned || hovered || star_hit.hovered() {
                        Self::draw_fly_star_icon(&rc, r_w - 14.0, row_h * 0.5, 5.2, clip.pinned, star_col);
                    }

                    let mut right_reserved = 30.0_f32;
                    if !note_tag.is_empty() || hovered {
                        let disp_note = if note_tag.is_empty() { "备注" } else { note_tag.as_str() };
                        let nw = rc.text_w(disp_note, 9.8, W::Regular);
                        let note_x = r_w - 28.0 - nw - 14.0;
                        let note_hit = rc.hit(note_x - 2.0, 4.0, nw + 18.0, row_h - 8.0, ("fly-clip-note", orig_idx));
                        let ncol = if note_hit.hovered() { theme::WHITE } else { Color32::from_gray(155) };
                        paint::pencil(&rc, note_x + 4.5, row_h * 0.5, 8.2, ncol);
                        rc.text(note_x + 11.5, row_h * 0.5 + 3.4, disp_note, 9.8, W::Regular, ncol, H::Left);
                        right_reserved = r_w - note_x + 8.0;
                        if note_hit.clicked() {
                            action = Some((orig_idx, 2, clip.text.clone()));
                        }
                    }

                    let show_fly_push = !cfg!(test) && clip.secret_kind.is_none() && crate::lan_share::is_running() && hovered;
                    if show_fly_push {
                        let px = r_w - 28.0 - if !note_tag.is_empty() || hovered { rc.text_w(if note_tag.is_empty() { "备注" } else { note_tag.as_str() }, 9.8, W::Regular) + 34.0 } else { 18.0 };
                        let phit = rc.hit(px - 2.0, 4.0, 18.0, row_h - 8.0, ("fly-clip-push", orig_idx))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(crate::locale::tx("推送到手机（链接自动接力打开）"));
                        let pcol = if phit.hovered() { Color32::from_rgb(52, 211, 153) } else { Color32::from_gray(165) };
                        rc.centered_text(px + 7.0, row_h * 0.5, "↗", 10.0, W::Bold, pcol, H::Center);
                        right_reserved = r_w - px + 8.0;
                        if phit.clicked() {
                            action = Some((orig_idx, 4, clip.text.clone()));
                        }
                    }

                    // 中间单行剪贴板文本（完全对齐图一；敏感凭据强制脱敏）
                    let preview_one_line = if let Some(sk) = clip.secret_kind {
                        let rem = clip.remaining_secret_secs(std::time::Instant::now()).unwrap_or(0);
                        format!("{} ({rem}s)", crate::clipboard::mask_secret_preview(&clip.text, sk))
                    } else {
                        crate::clipboard::preview(&clip.text)
                    };
                    let fit_txt = rc.fit(&preview_one_line, 11.0, W::Semibold, (r_w - 26.0 - right_reserved).max(80.0));
                    rc.text(
                        24.0,
                        row_h * 0.5 + 3.8,
                        &fit_txt,
                        11.0,
                        W::Semibold,
                        if clip.secret_kind.is_some() { Color32::from_rgb(251, 191, 36) } else { theme::WHITE },
                        H::Left,
                    );

                    // 底部分割细线
                    rc.seg((2.0, row_h - 0.6), (r_w - 2.0, row_h - 0.6), 0.6, Color32::from_white_alpha(14));

                    if star_hit.clicked() {
                        action = Some((orig_idx, 1, String::new()));
                    } else if hit.secondary_clicked() {
                        action = Some((orig_idx, 3, String::new()));
                    } else if hit.clicked() && action.is_none() {
                        action = Some((orig_idx, 0, String::new()));
                    }
                }
            });

        if let Some((_index, kind, key_txt)) = action {
            match kind {
                0 => {
                    let auto_p = crate::auralsle_ai_status::config::get().clipboard_auto_paste;
                    crate::clipboard::paste_clip_to_active_window(c.ui.ctx(), &key_txt, auto_p);
                    self.clip_first = 0;
                    self.apply_clipboard_post_paste_mode(auto_p, true);
                }
                1 => {
                    let limit = {
                        let mut h = self.clipboard.lock();
                        h.position(&key_txt).is_some_and(|p| !h.toggle_pin(p))
                    };
                    if limit {
                        self.say(format!("最多收藏 {} 条", crate::clipboard::MAX_PINNED));
                    }
                }
                2 => {
                    let presets = ["官网", "重要", "代码", "命令", "账号", ""];
                    crate::auralsle_ai_status::config::update(|c| {
                        let cur = c.clip_notes.iter().find(|(k, _)| k == &key_txt).map(|(_, v)| v.as_str()).unwrap_or("");
                        let next_idx = presets.iter().position(|&p| p == cur).map(|i| (i + 1) % presets.len()).unwrap_or(0);
                        let next_val = presets[next_idx];
                        if let Some(entry) = c.clip_notes.iter_mut().find(|(k, _)| k == &key_txt) {
                            entry.1 = next_val.to_owned();
                        } else {
                            c.clip_notes.push((key_txt, next_val.to_owned()));
                        }
                    });
                }
                4 => {
                    if crate::clipboard::is_image_clip(&key_txt) {
                        if let Some((_, _, path)) = crate::clipboard::parse_image_clip(&key_txt) {
                            if let Ok(bytes) = std::fs::read(&path) {
                                crate::lan_share::push_image_clipboard_now(&bytes);
                                self.say("已推送图片到手机");
                            }
                        }
                    } else if let Some(url) = crate::clipboard::extract_first_url(&key_txt) {
                        crate::lan_share::push_current_clipboard_now(&key_txt);
                        crate::lan_share::runtime().enqueue_command("open_url", &url, None);
                        self.say("已推送链接到手机打开");
                    } else {
                        crate::lan_share::push_current_clipboard_now(&key_txt);
                    }
                }
                _ => {
                    let mut h = self.clipboard.lock();
                    if let Some(p) = h.position(&key_txt) { h.remove(p); }
                }
            }
        }
    }

    /// 完美移植 flyl1u/fly-island 待办页面 UI（图二 image_fd88c0.png）：
    /// - 顶栏：左侧三段胶囊 `[📋 待办] [📝] [📅]`，右侧蓝色进度条 + `1/3` 完成比例
    /// - 输入框：全宽圆角输入框 `+ 添加 YYYY-MM-DD 的待办` + 右侧 `📅 今天`
    /// - 待办列表：平滑滚动列表（15×15 圆角方形勾选框、已完成绿色对勾+删除线、未完成右侧 `▷ 开始` 专注按钮 + `🗑` 删除图标）
    fn draw_fly_todo_page(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        let c_shifted = c.shifted(0.0, if cfg!(test) { 0.0 } else { -16.0 });
        let c = &c_shifted;
        let (done, total) = self.todos.progress(&env.today);
        let cfg = crate::auralsle_ai_status::config::get();
        let sub_tab = cfg.todo_sub_tab.min(2);

        // 1. 顶部分段栏 `[📋 待办] [📝] [📅]`（按当前语种宽度动态伸展）
        let todo_tab_w = (20.0 + c.text_w("待办", 10.2, W::Bold) + 8.0).clamp(50.0, 88.0);
        let strip_total_w = todo_tab_w + 52.0;
        c.fill(38.0, 31.0, strip_total_w, 22.0, 6.5, Color32::from_white_alpha(12));
        c.stroke(38.0, 31.0, strip_total_w, 22.0, 6.5, 0.8, Color32::from_white_alpha(18));

        let tab_specs: [(u8, f32, f32); 3] = [
            (0, 40.0, todo_tab_w), // [📋 待办]
            (1, 40.0 + todo_tab_w + 2.0, 22.0), // [📝]
            (2, 40.0 + todo_tab_w + 26.0, 22.0), // [📅]
        ];
        for (tid, tx, tw) in tab_specs {
            let active = sub_tab == tid;
            let hit = c.hit(tx, 32.0, tw, 20.0, ("fly-todo-subtab", tid));
            if active {
                c.fill(tx, 32.5, tw, 19.0, 5.0, Color32::from_white_alpha(26));
            } else if hit.hovered() {
                c.fill(tx, 32.5, tw, 19.0, 5.0, Color32::from_white_alpha(10));
            }
            let col = if active { theme::WHITE } else { Color32::from_gray(172) };
            match tid {
                0 => {
                    Self::draw_fly_clip_row_icon(c, tx + 10.5, 42.0, col);
                    c.text(tx + 19.0, 45.8, &c.fit("待办", 10.2, W::Bold, (tw - 23.0).max(20.0)), 10.2, W::Bold, col, H::Left);
                }
                1 => {
                    c.stroke(tx + 6.5, 36.8, 8.5, 10.2, 1.5, 1.1, col);
                    paint::pencil(c, tx + 12.2, 41.5, 7.5, col);
                }
                _ => {
                    c.stroke(tx + 6.2, 37.2, 9.6, 9.4, 1.6, 1.1, col);
                    c.seg((tx + 6.2, 40.2), (tx + 15.8, 40.2), 1.0, col);
                    c.seg((tx + 8.8, 35.8), (tx + 8.8, 37.8), 1.1, col);
                    c.seg((tx + 13.2, 35.8), (tx + 13.2, 37.8), 1.1, col);
                }
            }
            if hit.clicked() && sub_tab != tid {
                crate::auralsle_ai_status::config::update(|c| c.todo_sub_tab = tid);
            }
        }

        // 右上角进度条与 `done/total` (x = 282..378, y = 39..45)
        let ratio = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
        c.fill(282.0, 40.2, 62.0, 4.6, 2.3, Color32::from_white_alpha(24));
        if ratio > 0.01 {
            c.fill(282.0, 40.2, (62.0 * ratio).max(4.6), 4.6, 2.3, Color32::from_rgb(56, 189, 248));
        }
        c.text(377.0, 45.8, &format!("{done}/{total}"), 10.6, W::Semibold, Color32::from_gray(215), H::Right);

        // 2. 全宽添加待办输入框 `+ 添加 YYYY-MM-DD 的待办   📅 今天` (x = 38..378, y = 58..85)
        c.fill(38.0, 58.0, 340.0, 27.0, 6.5, Color32::from_white_alpha(10));
        c.seg((45.5, 71.5), (51.5, 71.5), 1.3, Color32::from_gray(165));
        c.seg((48.5, 68.5), (48.5, 74.5), 1.3, Color32::from_gray(165));
        let plus_hit = if c.live {
            Some(c.hit(38.0, 58.0, 20.0, 27.0, "fly-todo-plus-btn"))
        } else {
            None
        };

        // 右侧 `📅 今天` 标签按钮（按当前语种宽度动态左移，避免超出右边界）
        let today_lbl_w = c.text_w("今天", 9.8, W::Semibold);
        let today_btn_w = (18.0 + today_lbl_w + 8.0).clamp(46.0, 78.0);
        let today_btn_x = 376.0 - today_btn_w;
        c.stroke(today_btn_x + 4.0, 66.8, 9.2, 9.0, 1.5, 1.05, Color32::from_gray(172));
        c.seg((today_btn_x + 4.0, 69.6), (today_btn_x + 13.2, 69.6), 0.9, Color32::from_gray(172));
        c.text(today_btn_x + 17.0, 75.2, &c.fit("今天", 9.8, W::Semibold, (today_btn_w - 20.0).max(20.0)), 9.8, W::Semibold, Color32::from_gray(192), H::Left);
        let today_btn = c.hit(today_btn_x, 60.0, today_btn_w, 23.0, "fly-todo-today-btn");
        if today_btn.clicked() && !self.todos.items.is_empty() {
            self.open_task_reminder(0);
        }

        if c.live {
            let has_text_before = !self.buf.trim().is_empty();
            let input_w = if has_text_before { (today_btn_x - 108.0).max(120.0) } else { (today_btn_x - 66.0).max(160.0) };
            let input_rect = c.rect(60.0, 62.5, input_w, 18.0);
            let mut input_ui = egui::Ui::new(
                c.ui.ctx().clone(),
                egui::Id::new(("fly-todo-input-ui", c.live)),
                egui::UiBuilder::new()
                    .max_rect(input_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .layer_id(c.painter.layer_id())
                    .style(c.ui.style().clone()),
            );
            input_ui.set_clip_rect(input_rect.expand2(egui::vec2(2.0, 2.0)).intersect(c.painter.clip_rect()));
            input_ui.set_opacity(c.painter.opacity());
            input_ui.visuals_mut().text_cursor.blink = true;
            input_ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.6_f32, theme::WHITE);
            let mut buf = std::mem::take(&mut self.buf);
            let te = egui::TextEdit::singleline(&mut buf)
                .id(egui::Id::new("fly-todo-inline-input"))
                .frame(false)
                .margin(egui::Margin::symmetric(2, 0))
                .text_color(theme::WHITE)
                .font(theme::font(11.0, W::Regular))
                .desired_width(input_rect.width());
            let resp = input_ui.add(te);
            let is_empty = buf.is_empty();
            let has_text = !buf.trim().is_empty();
            self.buf = buf;

            let mut add_btn_clicked = false;
            if has_text {
                let add_hit = c.hit(286.0, 61.5, 40.0, 20.0, "fly-todo-add-btn");
                let fill_col = if add_hit.hovered() {
                    Color32::from_rgb(36, 148, 242)
                } else {
                    Color32::from_rgb(14, 118, 224)
                };
                c.fill(286.0, 61.5, 40.0, 20.0, 5.0, fill_col);
                c.centered_text(306.0, 71.5, "添加", 10.0, W::Bold, theme::WHITE, H::Center);
                if add_hit.clicked() {
                    add_btn_clicked = true;
                }
            }

            crate::bencho_ui::draw_label_input_chrome_ex(
                &c.painter,
                c.ui.ctx(),
                resp.id,
                c.rect(38.0, 58.0, 340.0, 27.0),
                &format!("添加 {} 的待办", env.today),
                resp.has_focus(),
                !is_empty,
                6.5,
                true,
                10.5 * c.s,
                None,
                22.0 * c.s,
                (today_btn_w + 8.0) * c.s,
            );
            // 不再把 `self.adding = true` 绑死到内联输入框，防止输入文字后 `is_editing()` 锁定岛体导致鼠标移出无法收起
            if resp.clicked() || resp.gained_focus() {
                cmds.push(Cmd::Focus);
            }
            if resp.has_focus() || resp.clicked() {
                self.inline_input_focused = true;
            }
            let plus_clicked = plus_hit.as_ref().is_some_and(|h| h.clicked());
            if plus_clicked && !has_text {
                resp.request_focus();
                cmds.push(Cmd::Focus);
            }
            let enter_submit = (resp.lost_focus() || resp.has_focus())
                && !self.todo_ime_frame
                && c.ui.input(|i| i.key_pressed(egui::Key::Enter));
            let esc_pressed = (resp.lost_focus() || resp.has_focus())
                && !self.todo_ime_frame
                && c.ui.input(|i| i.key_pressed(egui::Key::Escape));
            let lost_window = c.ui.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false)))
            });

            if enter_submit || add_btn_clicked || (plus_clicked && has_text) {
                let text = self.buf.trim().to_string();
                if !text.is_empty() {
                    self.todo_first = 0;
                    self.todos.items.insert(0, crate::model::TodoItem::new(text));
                    self.todos.save();
                    self.todo_pop.vel += 6.0;
                    self.buf.clear();
                }
                resp.surrender_focus();
                self.adding = false;
                self.todo_input_focused = false;
                self.todo_ime_active = false;
            } else if esc_pressed || (!self.todo_ime_frame && (resp.clicked_elsewhere() || lost_window)) || !self.open {
                resp.surrender_focus();
                self.adding = false;
                self.todo_input_focused = false;
                self.todo_ime_active = false;
            }
        } else {
            crate::bencho_ui::draw_label_input_chrome_ex(
                &c.painter,
                c.ui.ctx(),
                egui::Id::new("fly-todo-inline-input"),
                c.rect(38.0, 58.0, 340.0, 27.0),
                &format!("添加 {} 的待办", env.today),
                false,
                false,
                6.5,
                true,
                10.5 * c.s,
                None,
                22.0 * c.s,
                (today_btn_w + 8.0) * c.s,
            );
        }

        // 3. 待办滚动列表 (x = 38..378, y = 89..202)
        // sub_tab == 0 时保持稳定顺序以便就地播放 Bencho Checklist 勾选、划掉与重力塌落堆叠动效。
        let order: Vec<usize> = if sub_tab == 0 {
            (0..self.todos.items.len()).collect()
        } else {
            self.todos
                .display_order(&env.today)
                .into_iter()
                .filter(|&i| {
                    let item = &self.todos.items[i];
                    match sub_tab {
                        1 => !item.done_for(&env.today),
                        2 => item.is_repeating() || item.due.is_some(),
                        _ => true,
                    }
                })
                .collect()
        };

        if order.is_empty() {
            c.text(208.0, 138.0, "今天还没有待办安排", 11.5, W::Semibold, Color32::from_gray(165), H::Center);
            c.text(208.0, 156.0, "在上方输入框输入待办事项并按回车即可快速添加", 9.8, W::Regular, Color32::from_gray(125), H::Center);
            return;
        }

        let tab_inset = if !cfg!(test) && crate::auralsle_ai_status::config::get().bottom_tabs_active() {
            16.0
        } else {
            0.0
        };
        let todo_bottom = ((self.h.pos / c.s) - 6.0 - 28.0 - tab_inset).clamp(150.0, 244.0);
        let list_rect = Rect::from_min_max(Pos2::new(38.0, 89.0), Pos2::new(378.0, todo_bottom));
        let row_h = 34.0_f32;
        let r_w = list_rect.width() - 4.0;
        let mut todo_action: Option<(usize, u8)> = None; // 0 切换完成 1 开始专注 2 删除 3 编辑提醒

        let instant = cfg!(test) || c.ui.ctx().style().animation_time <= 0.0;
        let fell = sub_tab == 0
            && !order.is_empty()
            && order.iter().all(|&i| self.todos.items[i].done_for(&env.today));
        let runs: Vec<f32> = if sub_tab == 0 {
            order
                .iter()
                .map(|&i| {
                    let item = &self.todos.items[i];
                    let checked = item.done_for(&env.today);
                    let right_pad = if checked { 28.0 } else { 74.0 };
                    let fit_t = c.fit(&item.text, 11.4, W::Semibold, (r_w - 28.0 - right_pad).max(80.0));
                    28.0 + c.text_w(&fit_t, 11.4, W::Semibold)
                })
                .collect()
        } else {
            Vec::new()
        };
        let heap_offsets = if sub_tab == 0 {
            let targets = crate::bencho_ui::compute_checklist_heap(
                &runs,
                row_h,
                24.0,
                (r_w - 64.0).max(120.0),
                list_rect.height(),
            );
            crate::bencho_ui::step_checklist_heap(
                c.ui.ctx(),
                egui::Id::new("fly-todo-checklist-heap"),
                fell,
                &targets,
                instant,
            )
        } else {
            Vec::new()
        };
        let heap_active = fell
            || heap_offsets
                .iter()
                .any(|o| o.0.abs() > 0.25 || o.1.abs() > 0.05 || o.2.abs() > 0.25);

        let draw_row = |ui: &mut egui::Ui,
                        row_origin: Pos2,
                        i: usize,
                        item: &crate::model::TodoItem,
                        slip_dx: f32,
                        slip_dy: f32,
                        rot_deg: f32,
                        opaque_slip: bool,
                        todo_action: &mut Option<(usize, u8)>| {
            let checked = item.done_for(&env.today);
            let shifted = row_origin + egui::vec2(slip_dx * c.s, slip_dy * c.s);
            let mut rc = Card::new(ui, shifted, ui.clip_rect());
            rc.s = c.s;
            rc.live = c.live;

            let row_hit = rc.hit(0.0, 0.0, r_w, row_h - 1.0, ("fly-todo-r17", i, item.text.as_str()));
            let pivot = egui::pos2(r_w * 0.72, row_h * 0.5);
            let rot_pt = |x: f32, y: f32| -> Pos2 {
                if opaque_slip && rot_deg.abs() > 0.05 {
                    crate::bencho_ui::rotate_point_deg(egui::pos2(x, y), pivot, rot_deg)
                } else {
                    egui::pos2(x, y)
                }
            };
            if opaque_slip {
                let slip_bg = if row_hit.hovered() {
                    Color32::from_rgb(32, 35, 44)
                } else {
                    Color32::from_rgb(24, 26, 33)
                };
                if rot_deg.abs() <= 0.05 {
                    rc.fill(0.0, 1.0, r_w, row_h - 2.0, 7.0, slip_bg);
                    rc.stroke(0.0, 1.0, r_w, row_h - 2.0, 7.0, 0.8, Color32::from_white_alpha(20));
                } else {
                    let base_corners = [
                        egui::pos2(0.0, 1.0),
                        egui::pos2(r_w, 1.0),
                        egui::pos2(r_w, row_h - 2.0),
                        egui::pos2(0.0, row_h - 2.0),
                    ];
                    let poly: Vec<Pos2> = base_corners
                        .into_iter()
                        .map(|p| {
                            let rp = crate::bencho_ui::rotate_point_deg(p, pivot, rot_deg);
                            rc.pos(rp.x, rp.y)
                        })
                        .collect();
                    rc.painter.add(egui::Shape::convex_polygon(
                        poly,
                        slip_bg,
                        egui::Stroke::new(0.8 * c.s, Color32::from_white_alpha(20)),
                    ));
                }
            } else if row_hit.hovered() {
                rc.fill(0.0, 1.0, r_w, row_h - 2.0, 6.0, Color32::from_white_alpha(10));
            }

            let (raw_t, held, cut, word_alpha) = crate::bencho_ui::step_checklist_row(
                c.ui.ctx(),
                egui::Id::new(("fly-todo-chk", i, item.text.as_str())),
                checked,
                instant,
            );

            // 左侧 14×14 Bencho 弹性方框 + 渐进折线对勾（与倾斜纸条同步锚定）
            let box_c = rot_pt(11.5, row_h * 0.5);
            crate::bencho_ui::draw_checklist_checkbox(&rc, box_c.x - 7.0, box_c.y - 7.0, 14.0, raw_t, held);

            // 右侧 `▷ 开始` 按钮（未完成项显示）与 `🗑` 删除按钮
            let del_c = rot_pt(r_w - 12.0, row_h * 0.5);
            let del_hit = rc.hit(del_c.x - 10.0, del_c.y - 12.0, 20.0, 24.0, ("fly-todo-del17", i));
            let del_col = if del_hit.hovered() { theme::RED } else { Color32::from_gray(148) };
            Self::draw_fly_trash_icon(&rc, del_c.x, del_c.y, del_col);

            let mut right_pad = 28.0_f32;
            if !checked {
                let start_hit = rc.hit(r_w - 68.0, 5.0, 42.0, row_h - 10.0, ("fly-todo-start17", i));
                let scol = if start_hit.hovered() { theme::WHITE } else { Color32::from_gray(205) };
                let tri_cx = r_w - 60.0;
                let tri_cy = row_h * 0.5;
                rc.path(&[(tri_cx - 2.8, tri_cy - 3.6), (tri_cx + 3.2, tri_cy), (tri_cx - 2.8, tri_cy + 3.6), (tri_cx - 2.8, tri_cy - 3.6)], 1.15, scol);
                rc.text(r_w - 52.0, row_h * 0.5 + 3.6, "开始", 10.4, W::Semibold, scol, H::Left);
                right_pad = 74.0;
                if start_hit.clicked() {
                    *todo_action = Some((i, 1));
                }
            }

            // 中间待办标题 + word_alpha 墨水渐隐 + cut 滞后扫过删除线
            let txt_col = paint::alpha(theme::WHITE, word_alpha);
            let fit_t = rc.fit(&item.text, 11.4, W::Semibold, (r_w - 28.0 - right_pad).max(80.0));
            let txt_c = rot_pt(26.0, row_h * 0.5);
            let tw = rc.text(txt_c.x, txt_c.y + 4.0, &fit_t, 11.4, W::Semibold, txt_col, H::Left);
            if cut > 0.005 {
                let strike_col = Color32::from_rgba_unmultiplied(185, 190, 200, (cut.clamp(0.0, 1.0) * 195.0) as u8);
                rc.seg((txt_c.x, txt_c.y - 0.3), (txt_c.x + tw * cut, txt_c.y - 0.3), 1.25, strike_col);
            }

            if !opaque_slip {
                rc.seg((2.0, row_h - 0.6), (r_w - 2.0, row_h - 0.6), 0.6, Color32::from_white_alpha(14));
            }

            if del_hit.clicked() {
                *todo_action = Some((i, 2));
            } else if row_hit.secondary_clicked() {
                *todo_action = Some((i, 3));
            } else if row_hit.clicked() && todo_action.is_none() {
                *todo_action = Some((i, 0));
            }
        };

        let mut content = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("fly-todo-v17-list", sub_tab, c.live)),
            egui::UiBuilder::new()
                .max_rect(c.rect(list_rect.left(), list_rect.top(), list_rect.width(), list_rect.height()))
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        content.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
        content.set_clip_rect(
            c.rect(
                list_rect.left() - if heap_active { 10.0 } else { 0.0 },
                list_rect.top(),
                list_rect.width() + if heap_active { 20.0 } else { 0.0 },
                list_rect.height() + if heap_active { 10.0 } else { 0.0 },
            )
            .intersect(c.painter.clip_rect()),
        );
        content.set_opacity(c.painter.opacity());
        if !c.live {
            content.disable();
        }
        content.spacing_mut().item_spacing.y = 0.0;
        content.spacing_mut().scroll.floating = true;
        content.spacing_mut().scroll.bar_width = 3.0 * c.s;

        if heap_active && sub_tab == 0 {
            let base_origin = c.pos(list_rect.left(), list_rect.top());
            // 倒序绘制（n-1 到 0），使上层滑落纸条落于下层之上形成完整物理压叠层次
            for r_idx in (0..order.len()).rev() {
                let i = order[r_idx];
                let item = &self.todos.items[i];
                let (dy, dx, rot) = heap_offsets.get(r_idx).copied().unwrap_or((0.0, 0.0, 0.0));
                let row_origin = base_origin + egui::vec2(0.0, r_idx as f32 * row_h * c.s);
                draw_row(&mut content, row_origin, i, item, dx, dy, rot, true, &mut todo_action);
            }
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("fly-todo-v17-scroll", sub_tab, c.live))
                .max_height(list_rect.height() * c.s)
                .auto_shrink([false, false])
                .show_rows(&mut content, row_h * c.s, order.len(), |ui, range| {
                    for r_idx in range {
                        let i = order[r_idx];
                        let item = &self.todos.items[i];
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(r_w * c.s, row_h * c.s), egui::Sense::hover());
                        draw_row(ui, rect.min, i, item, 0.0, 0.0, 0.0, false, &mut todo_action);
                    }
                });
        }

        if let Some((i, act)) = todo_action {
            if i < self.todos.items.len() {
                match act {
                    0 => {
                        let now_done = self.todos.items[i].done_for(&env.today);
                        self.todos.items[i].toggle(&env.today);
                        self.todos.save();
                        if !now_done {
                            self.todo_pop.vel += 5.0;
                            self.pet.react(crate::extras::PetState::Happy);
                        }
                    }
                    1 => {
                        self.pomo.phase = crate::app::Phase::Focus;
                        self.pomo.remaining = self.phase_secs(crate::app::Phase::Focus);
                        self.pomo.running = true;
                        self.show_page(1);
                    }
                    2 => {
                        self.todos.items.remove(i);
                        self.todos.save();
                    }
                    _ => {
                        self.open_task_dialog(i);
                    }
                }
            }
        }
    }
}


pub(crate) fn is_mirrored_notification_record(r: &crate::model::NotificationRecord) -> bool {
    r.app_id.trim().to_ascii_lowercase().starts_with("oppo-mirror:")
}

pub(crate) fn notification_record_source_badge(r: &crate::model::NotificationRecord) -> (&'static str, bool) {
    if is_mirrored_notification_record(r) {
        ("手机镜像", true)
    } else {
        ("电脑", false)
    }
}

pub(crate) fn is_clone_notification_record(r: &crate::model::NotificationRecord) -> bool {
    r.app_name.contains("分身")
        || r.app_id.contains("#u")
        || r.app_id.contains("#clone")
}

pub(crate) fn notification_record_slot_tag(r: &crate::model::NotificationRecord) -> Option<(&'static str, bool)> {
    if is_clone_notification_record(r) {
        Some(("分身", true))
    } else if r.app_id.starts_with("oppo-mirror:") {
        Some(("主应用", false))
    } else {
        None
    }
}

/// [修复需求 15 图8 `image_39d1c6.jpg`]：严格判定是否为真实腾讯 QQ / TIM 聊天消息，
/// 彻底剔除 QQ音乐 (`qqmusic`)、QQ浏览器 (`qqbrowser`)、QQ输入法 (`qqpinyin`)、QQ影音、腾讯视频、QQ游戏与播放器歌单加载状态通知！
pub(crate) fn is_strict_qq_chat_record(r: &crate::model::NotificationRecord) -> bool {
    let app_l = r.app_name.trim().to_ascii_lowercase();
    let id_l = r.app_id.trim().to_ascii_lowercase();
    let title_l = r.title.trim().to_ascii_lowercase();
    let body_l = r.body.trim().to_ascii_lowercase();
    for bad in [
        "qq音乐",
        "qqmusic",
        "qq 音乐",
        "qq浏览器",
        "qqbrowser",
        "qq输入法",
        "qqpinyin",
        "qq影音",
        "qqplayer",
        "qq游戏",
        "qqgame",
        "腾讯视频",
        "qqlive",
        "qq邮箱",
        "qqmail",
        "qq旋风",
        "qq安全",
        "qq电脑管家",
        "正在加载列表",
        "点击选择歌曲播放",
    ] {
        if app_l.contains(bad) || id_l.contains(bad) || title_l.contains(bad) || body_l.contains(bad) {
            return false;
        }
    }
    app_l == "qq"
        || app_l == "qq分身"
        || app_l.starts_with("qq ")
        || app_l == "tim"
        || app_l == "腾讯qq"
        || app_l == "手机qq"
        || id_l == "qq"
        || id_l.ends_with(".qq")
        || id_l.contains("tencent.qq")
        || id_l.contains("tencent.mobileqq")
        || id_l.contains("tencent.tim")
        || title_l.starts_with("qq ·")
}

impl crate::app::App {
    #[allow(dead_code)]
    pub(crate) fn glance_lyric_triplet(&self) -> (String, String, String, f32) {
        if let Some(lyrics) = &self.ly.lyrics {
            if !lyrics.lines.is_empty() {
                let pos = self.lyric_position();
                let k_pos = self.karaoke_position();
                let line_found = if lyrics.synced {
                    lyrics.index_at(pos)
                } else {
                    Some(((pos.max(0.0) / 4.0) as usize) % lyrics.lines.len())
                };
                let idx = line_found.unwrap_or(0);
                let prev_s = if idx > 0 {
                    lyrics.lines.get(idx - 1).map(|l| l.text.trim().to_owned()).unwrap_or_default()
                } else {
                    String::new()
                };
                let cur_s = lyrics
                    .lines
                    .get(idx)
                    .map(|l| crate::lyrics::normalize_lyric_whitespace(&l.text))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.current_music_lyric_text().0);
                let next_s = lyrics.lines.get(idx + 1).map(|l| crate::lyrics::normalize_lyric_whitespace(&l.text)).unwrap_or_default();
                let cur_t1 = Self::next_distinct_lyric_time(&lyrics.lines, idx, 3.5, self.media.duration as f32);
                let p_word = if !lyrics.synced {
                    0.85
                } else if line_found.is_none() {
                    0.0
                } else {
                    lyrics.lines.get(idx).map_or(1.0, |l| l.word_progress(cur_t1, k_pos))
                };
                return (crate::lyrics::normalize_lyric_whitespace(&prev_s), cur_s, next_s, p_word);
            }
        }
        (String::new(), self.current_music_lyric_text().0, String::new(), 1.0)
    }

    #[allow(dead_code)]
    pub(crate) fn current_music_lyric_translation(&self) -> Option<String> {
        if self.media.title.is_empty() || !self.show_lyrics {
            return None;
        }
        let lyrics = self.ly.lyrics.as_ref()?;
        if lyrics.lines.is_empty() {
            return None;
        }
        let pos = self.lyric_position();
        let idx = if lyrics.synced { lyrics.index_at(pos).unwrap_or(0) } else { 0 };
        lyrics
            .lines
            .get(idx)
            .and_then(|l| l.translation.as_deref())
            .map(crate::lyrics::normalize_lyric_whitespace)
            .filter(|s| !s.is_empty())
    }
}

fn draw_karaoke_lyric_tinted(c: &Card, lx: f32, ly: f32, max_w: f32, text: &str, fsz: f32, prog: f32, tint: Color32) {
    let phase = if cfg!(test) { 0.0 } else { c.ui.ctx().input(|i| i.time) as f32 * 2.4 };
    let bob = if cfg!(test) { 0.0 } else { phase.sin() * 0.8 };
    let ly = ly + bob;
    let norm = crate::lyrics::normalize_lyric_whitespace(text);
    let total_tw = c.text_w(&norm, fsz, W::Bold);
    let box_x = lx - max_w * 0.5;
    let viewport = c.clipped(box_x, ly - fsz - 4.0, max_w, fsz + 10.0);
    let draw_x = if !cfg!(test) && total_tw > max_w + 0.5 {
        let sx = crate::auralsle_music::lyric_scroll_offset(total_tw, max_w, prog);
        box_x - sx
    } else {
        lx - total_tw * 0.5
    };
    viewport.karaoke_text_smooth_fade(
        draw_x,
        ly,
        &norm,
        fsz,
        W::Bold,
        H::Left,
        prog.clamp(0.0, 1.0),
        tint,
        Color32::from_white_alpha(115),
        Some(tint),
        false,
        (total_tw > max_w + 0.5).then_some((box_x, box_x + max_w, 12.0)),
    );
}

#[allow(dead_code)]
fn draw_karaoke_lyric(c: &Card, lx: f32, ly: f32, max_w: f32, text: &str, fsz: f32, prog: f32) {
    draw_karaoke_lyric_tinted(c, lx, ly, max_w, text, fsz, prog, theme::WHITE);
}

#[allow(dead_code)]
fn karaoke_wave_crest(c: &Card, edge: f32, ly: f32, fsz: f32, prog: f32, phase: f32, mid_line: bool) {
    if cfg!(test) || !mid_line || prog >= 0.995 {
        return;
    }
    let pulse = 0.42 + 0.34 * (phase * 1.7).sin().abs();
    let topy = ly - fsz + 1.0;
    let h = fsz * 1.05;
    c.fill(edge - 1.2, topy, 2.4, h, 1.2, Color32::from_white_alpha((150.0 * pulse) as u8));
    c.fill(edge - 4.2, topy + h * 0.12, 2.6, h * 0.76, 1.3, Color32::from_white_alpha((72.0 * pulse) as u8));
    for k in 0..3 {
        let t = phase + k as f32 * 2.1;
        let dy = t.sin() * h * 0.30;
        let a = (0.52 - k as f32 * 0.13).max(0.0);
        c.circle(edge - 2.0 - k as f32 * 3.4, ly - fsz * 0.55 + dy, 1.15, Color32::from_white_alpha((255.0 * a) as u8));
    }
}

fn format_notice_relative_time(at_unix: i64, compact: bool) -> String {
    let now_unix = chrono::Utc::now().timestamp();
    let diff = (now_unix - at_unix).max(0);
    if diff < 90 {
        return "刚刚".to_owned();
    }
    if !compact && diff < 3600 {
        return format!("{} 分钟前", diff / 60);
    }
    let Some(dt) = chrono::DateTime::from_timestamp(at_unix, 0) else {
        return "刚刚".to_owned();
    };
    let local = dt.with_timezone(&chrono::Local);
    let today = chrono::Local::now().date_naive();
    let d = local.date_naive();
    if d == today {
        local.format("%H:%M").to_string()
    } else if d == today.pred_opt().unwrap_or(today) {
        format!("昨天 {}", local.format("%H:%M"))
    } else if compact {
        local.format("%m-%d %H:%M").to_string()
    } else {
        local.format("%m月%d日 %H:%M").to_string()
    }
}

fn agent_icon_key(app_id: &str) -> Option<&str> {
    let raw = app_id.strip_prefix("agent:")?;
    Some(match raw {
        "qoder-cn" => "qoder",
        "workbuddy-ai" => "workbuddy",
        "trae-cn" => "trae",
        other => other,
    })
}

fn draw_notice_badge_icon(
    c: &Card,
    x: f32,
    y: f32,
    size: f32,
    app_id: &str,
    app_name: &str,
    accent: [u8; 3],
    dark: bool,
) {
    let rect = c.rect(x, y, size, size);
    let ctx = c.ui.ctx();
    let rounding = size * 0.25 * c.s;
    let ppp = ctx.pixels_per_point();
    if let Some(raw_id) = app_id.strip_prefix("agent:") {
        if let Some(tex) = crate::icons::extract_agent_harness_icon(ctx, raw_id) {
            c.painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            return;
        }
        if let Some(key) = agent_icon_key(app_id) {
            c.fill(
                x,
                y,
                size,
                size,
                size * 0.25,
                Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 36),
            );
            let px = ((size * 0.68) * c.s * ppp).round().max(1.0) as u32;
            if let Some(tex) = crate::auralsle_ai_status::ui::icon_texture(ctx, key, px) {
                let pad = size * 0.16;
                c.painter.image(
                    tex.id(),
                    c.rect(x + pad, y + pad, size - pad * 2.0, size - pad * 2.0),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                return;
            }
        }
    } else if let Some(tex) = crate::icons::extract_app_icon_texture(ctx, app_id, app_name) {
        let mut mesh = egui::Mesh::with_texture(tex.id());
        mesh.add_rect_with_uv(rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        let _ = rounding;
        c.painter.add(egui::Shape::mesh(mesh));
        return;
    }
    let plate_col = if dark {
        Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 46)
    } else {
        Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 34)
    };
    c.fill(x, y, size, size, size * 0.25, plate_col);
    let letter: String = app_name
        .chars()
        .find(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_else(|| "N".to_owned());
    let ink = Color32::from_rgb(accent[0], accent[1], accent[2]);
    c.centered_text(x + size * 0.5, y + size * 0.5, &letter, size * 0.44, W::Bold, ink, H::Center);
}

fn draw_notice_badge_icon_ui(
    ui: &egui::Ui,
    rect: Rect,
    app_id: &str,
    app_name: &str,
    accent: [u8; 3],
    dark: bool,
) {
    let ctx = ui.ctx();
    let size = rect.width();
    let rounding = size * 0.26;
    let ppp = ctx.pixels_per_point();
    if let Some(raw_id) = app_id.strip_prefix("agent:") {
        if let Some(tex) = crate::icons::extract_agent_harness_icon(ctx, raw_id) {
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            return;
        }
        if let Some(key) = agent_icon_key(app_id) {
            ui.painter().rect_filled(
                rect,
                rounding,
                Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 36),
            );
            let px = ((size * 0.68) * ppp).round().max(1.0) as u32;
            if let Some(tex) = crate::auralsle_ai_status::ui::icon_texture(ctx, key, px) {
                ui.painter().image(
                    tex.id(),
                    rect.shrink(size * 0.16),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                return;
            }
        }
    } else if let Some(tex) = crate::icons::extract_app_icon_texture(ctx, app_id, app_name) {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    let plate_col = if dark {
        Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 46)
    } else {
        Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 34)
    };
    ui.painter().rect_filled(rect, rounding, plate_col);
    let letter: String = app_name
        .chars()
        .find(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_else(|| "B".to_owned());
    let g = ui.painter().layout_no_wrap(
        letter,
        theme::font(size * 0.44, W::Bold),
        Color32::from_rgb(accent[0], accent[1], accent[2]),
    );
    let pos = rect.center() - g.size() * 0.5;
    ui.painter().galley(pos, g, Color32::from_rgb(accent[0], accent[1], accent[2]));
}

fn fit_text_ui(ui: &egui::Ui, text: &str, size: f32, w: W, max_w: f32) -> String {
    let font = theme::font(size, w);
    if ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = chars[..mid].iter().collect::<String>() + "…";
        if ui.painter().layout_no_wrap(cand, font.clone(), Color32::WHITE).size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

fn draw_mini_calendar_plus_icon(c: &Card, cx: f32, cy: f32, col: Color32) {
    c.stroke(cx - 5.2, cy - 4.4, 10.4, 9.2, 1.8, 1.15, col);
    c.seg((cx - 5.2, cy - 1.6), (cx + 5.2, cy - 1.6), 1.0, col);
    c.seg((cx - 2.6, cy - 5.8), (cx - 2.6, cy - 3.6), 1.15, col);
    c.seg((cx + 2.6, cy - 5.8), (cx + 2.6, cy - 3.6), 1.15, col);
    c.seg((cx - 2.2, cy + 1.6), (cx + 2.2, cy + 1.6), 1.15, col);
    c.seg((cx, cy - 0.6), (cx, cy + 3.8), 1.15, col);
}

fn draw_mini_todo_plus_icon(c: &Card, cx: f32, cy: f32, col: Color32) {
    c.seg((cx - 5.0, cy - 3.2), (cx + 2.2, cy - 3.2), 1.25, col);
    c.seg((cx - 5.0, cy), (cx + 2.2, cy), 1.25, col);
    c.seg((cx - 5.0, cy + 3.2), (cx + 0.2, cy + 3.2), 1.25, col);
    c.seg((cx + 1.8, cy + 2.4), (cx + 5.4, cy + 2.4), 1.25, col);
    c.seg((cx + 3.6, cy + 0.6), (cx + 3.6, cy + 4.2), 1.25, col);
}

fn draw_mini_open_arrow_icon(c: &Card, cx: f32, cy: f32, col: Color32) {
    c.stroke(cx - 5.0, cy - 4.2, 8.6, 8.6, 1.6, 1.2, col);
    c.seg((cx - 0.6, cy + 0.6), (cx + 4.6, cy - 4.6), 1.35, col);
    c.seg((cx + 1.0, cy - 4.6), (cx + 4.6, cy - 4.6), 1.35, col);
    c.seg((cx + 4.6, cy - 4.6), (cx + 4.6, cy - 1.0), 1.35, col);
}
