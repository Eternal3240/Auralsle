//! 系统文件缩略图 / 图标与本机软件真实图标提取器。
//!
//! - 置物架文件预览：优先用 `IShellItemImageFactory` 取 96 px 缩略图，失败再用 `SHGetFileInfoW` 取 32 px 大图标；
//! - 通知来源应用图标提取（`extract_app_icon_texture`）：优先使用运行时从 Windows 通知
//!   `AppInfo.DisplayInfo.GetLogo` 捕获的图标（缓存于 `%APPDATA%\Auralsle\icon-cache`），
//!   其次才从用户本机已安装应用（运行进程、注册表、开始菜单快捷方式）运行时提取，不内置任何第三方通知图标。

use eframe::egui::{self,ColorImage};
use std::path::{Path,PathBuf};
use std::collections::{HashMap,HashSet};
use std::sync::mpsc::{self,Receiver,SyncSender};

#[derive(Clone)]
pub(crate) struct Preview {pub image:Option<egui::TextureHandle>,pub metadata:String}
struct Loaded {image:Option<ColorImage>,metadata:String}
type ResultItem=(PathBuf,Loaded);

#[derive(Default)]
pub(crate) struct Cache {
    entries:HashMap<PathBuf,(Preview,u64)>,pending:HashSet<PathBuf>,
    worker:Option<(SyncSender<PathBuf>,Receiver<ResultItem>)>,generation:u64,
}

impl Cache {
    fn start(&mut self,ctx:egui::Context,load:impl Fn(&Path)->Loaded+Send+'static){
        let(tx,requests)=mpsc::sync_channel::<PathBuf>(8);let(results,rx)=mpsc::sync_channel(8);
        std::thread::Builder::new().name("auralsle-thumbnails".into()).spawn(move||{
            #[cfg(windows)] let initialized=unsafe{windows::Win32::System::Com::CoInitializeEx(None,windows::Win32::System::Com::COINIT_APARTMENTTHREADED).is_ok()};
            while let Ok(path)=requests.recv(){
                let preview=load(&path);
                if results.send((path,preview)).is_err(){break;}
                ctx.request_repaint();
            }
            #[cfg(windows)] if initialized{unsafe{windows::Win32::System::Com::CoUninitialize();}}
        }).ok();
        self.worker=Some((tx,rx));
    }
    pub fn get(&mut self,ctx:&egui::Context,path:&Path)->Option<Preview>{
        if self.worker.is_none(){self.start(ctx.clone(),load_preview);}
        let(tx,rx)=self.worker.as_ref().unwrap();
        while let Ok((path,loaded))=rx.try_recv(){
            if !self.pending.remove(&path){continue;}
            if self.entries.len()>=32{
                if let Some(oldest)=self.entries.iter().min_by_key(|(_,(_,used))|used).map(|(path,_)|path.clone()){self.entries.remove(&oldest);}
            }
            let image=loaded.image.map(|image|ctx.load_texture(format!("shelf:{}",path.display()),image,egui::TextureOptions::LINEAR));
            self.entries.insert(path,(Preview{image,metadata:loaded.metadata},self.generation));
        }
        self.generation=self.generation.wrapping_add(1);
        if let Some((preview,used))=self.entries.get_mut(path){*used=self.generation;return Some(preview.clone());}
        if !self.pending.contains(path) && tx.try_send(path.to_path_buf()).is_ok(){self.pending.insert(path.to_path_buf());}
        None
    }
    pub fn retain(&mut self,paths:&[PathBuf]){
        self.entries.retain(|path,_|paths.contains(path));self.pending.retain(|path|paths.contains(path));
    }
    pub fn remove(&mut self,path:&Path){self.entries.remove(path);self.pending.remove(path);}
    pub fn clear(&mut self){self.entries.clear();self.pending.clear();}
}

fn load_preview(path:&Path)->Loaded {
    let metadata=std::fs::metadata(path).map(|metadata|if metadata.is_dir(){"文件夹".into()}else{crate::model::human_size(metadata.len())}).unwrap_or_else(|_|"已移动".into());
    Loaded{image:file_icon(path),metadata}
}

fn preview_image(width:usize,height:usize,pixels:Vec<u8>)->Option<ColorImage>{
    let image=image::RgbaImage::from_raw(width as u32,height as u32,pixels)?;
    let image=image::DynamicImage::ImageRgba8(image).thumbnail(96,96).to_rgba8();
    Some(ColorImage::from_rgba_premultiplied([image.width()as usize,image.height()as usize],image.as_raw()))
}

#[cfg(windows)]
fn file_icon(path: &Path) -> Option<ColorImage> {
    if !path.exists() {
        return None;
    }
    if let Some((w, h, px)) = thumbnail(path, 96) {
        return preview_image(w,h,px);
    }
    shell_icon(path)
}

#[cfg(windows)]
fn thumbnail(path: &Path, size: i32) -> Option<(usize, usize, Vec<u8>)> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_RESIZETOFIT,
    };

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut core::ffi::c_void),
        );
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if got == 0 || w <= 0 || h <= 0 || w > 1024 || h > 1024 {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hbmp, 0, h as u32, Some(px.as_mut_ptr() as *mut core::ffi::c_void), &mut bmi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        if lines == 0 {
            return None;
        }
        // BGRA（预乘）→ RGBA；JPEG 之类的缩略图 alpha 全 0，当作不透明
        let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        Some((w as usize, h as usize, px))
    }
}

/// 从 Windows `.lnk` 快捷方式二进制数据中直接解析目标 `.exe` 或 `.ico` 的真实磁盘路径，
/// 从而直接提取目标程序的高清原生图标，彻底避免 `.lnk` 左下角自带的快捷方式小箭头！
#[cfg(windows)]
fn resolve_lnk_target_path(lnk_path: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(lnk_path).ok()?;
    // 1. 扫描 UTF-16LE 路径 (如 "C:\Program Files\...\xxx.exe")
    if bytes.len() >= 8 {
        let u16s: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text16 = String::from_utf16_lossy(&u16s);
        for part in text16.split('\0') {
            let trimmed = part.trim();
            if trimmed.len() > 6
                && trimmed.as_bytes().get(1) == Some(&b':')
                && (trimmed.to_ascii_lowercase().ends_with(".exe")
                    || trimmed.to_ascii_lowercase().ends_with(".ico"))
            {
                let pb = PathBuf::from(trimmed);
                if pb.is_file() {
                    return Some(pb);
                }
            }
        }
    }
    // 2. 扫描 ANSI/ASCII 路径
    let text8 = String::from_utf8_lossy(&bytes);
    for part in text8.split('\0') {
        let trimmed = part.trim();
        if trimmed.len() > 6
            && trimmed.as_bytes().get(1) == Some(&b':')
            && (trimmed.to_ascii_lowercase().ends_with(".exe")
                || trimmed.to_ascii_lowercase().ends_with(".ico"))
        {
            let pb = PathBuf::from(trimmed);
            if pb.is_file() {
                return Some(pb);
            }
        }
    }
    None
}

/// 检测提取出的图标是否为 Windows 默认无图标 `.exe` 占位图（外圈白底长方形 + 中心纯蓝小块，如图六中的 OPPO 互联错误图标）。
fn is_generic_windows_exe_icon(rgba: &[u8], w: usize, h: usize) -> bool {
    if rgba.len() != w * h * 4 || w < 16 || h < 16 {
        return false;
    }
    let mut white_gray_box = 0usize;
    let mut total_opaque = 0usize;
    for px in rgba.chunks_exact(4) {
        if px[3] > 180 {
            total_opaque += 1;
            let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
            if r > 210 && g > 210 && b > 210 && (r - g).abs() <= 12 && (g - b).abs() <= 12 {
                white_gray_box += 1;
            }
        }
    }
    // Windows 默认未知程序图标超过 55% 的不透明像素是灰白方框背景
    total_opaque > (w * h / 4) && white_gray_box * 100 / total_opaque.max(1) >= 54
}

#[cfg(windows)]
pub(crate) fn shell_icon(path: &Path) -> Option<ColorImage> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::Shell::{SHDefExtractIconW, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON};

    // 若传入的是 .lnk 快捷方式，优先解析其指向的真实 .exe/.ico 目标，彻底消除左下角快捷方式箭头
    let target_buf: PathBuf;
    let effective_path = if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
    {
        if let Some(resolved) = resolve_lnk_target_path(path) {
            target_buf = resolved;
            target_buf.as_path()
        } else {
            path
        }
    } else {
        path
    };

    // 升级为 64×64 高清尺寸（通过 SHDefExtractIconW 直接提取 64×64 大尺寸图标，解决高分屏通知历史图标模糊）
    const SIZE: i32 = 64;
    let mut wide: Vec<u16> = effective_path.as_os_str().encode_wide().collect();
    wide.push(0);

    let mut hicon_large = HICON::default();
    let mut hicon_small = HICON::default();
    let extracted_hd = unsafe {
        SHDefExtractIconW(
            PCWSTR(wide.as_ptr()),
            0,
            0,
            Some(&mut hicon_large),
            Some(&mut hicon_small),
            (SIZE as u32) | ((16u32) << 16),
        )
        .is_ok()
            && !hicon_large.is_invalid()
    };
    if !hicon_small.is_invalid() {
        unsafe {
            let _ = DestroyIcon(hicon_small);
        }
    }

    let icon = if extracted_hd {
        hicon_large
    } else {
        let mut info = SHFILEINFOW::default();
        let ok = unsafe {
            SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                Default::default(),
                Some(&mut info),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        if ok == 0 || info.hIcon.is_invalid() {
            return None;
        }
        info.hIcon
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let rgba = unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            let _ = DestroyIcon(icon);
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // 自上而下
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut out = None;
        if let Ok(bmp) = bmp {
            if !bits.is_null() {
                let old = SelectObject(dc, HGDIOBJ(bmp.0));
                let _ = DrawIconEx(dc, 0, 0, icon, SIZE, SIZE, 0, None, DI_NORMAL);
                SelectObject(dc, old);
                // 图标是 32 位 BGRA（直通 alpha）
                let n = (SIZE * SIZE) as usize;
                let src = std::slice::from_raw_parts(bits as *const u8, n * 4);
                out = Some(src.to_vec());
            }
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(icon);
        out
    };
    let mut src = rgba?;
    // BGRA -> RGBA
    for px in src.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    if src.iter().all(|&b| b == 0) {
        return None;
    }
    // 自动剥离部分 Windows 应用图标外圈的纯白底框/白色遮罩（从四角向内透明化连续的纯白/浅灰底板像素）
    strip_icon_white_outer_mask(&mut src, SIZE as usize, SIZE as usize);
    let img = ColorImage::from_rgba_unmultiplied([SIZE as usize, SIZE as usize], &src);
    Some(img)
}


/// 从图标四周边缘向内执行 Flood-Fill 剥离外圈白色/亮灰底框遮罩，保留中心软件主体图标。
fn strip_icon_white_outer_mask(rgba: &mut [u8], w: usize, h: usize) {
    if rgba.len() != w * h * 4 || w < 8 || h < 8 {
        return;
    }
    // 判定是否为外围透明留白或无彩度的白色/浅灰/抗锯齿灰白边框像素（如 OPPO 互联、手机通知等外圈白底圆角框及其外沿 1px 灰边）
    fn is_outer_neutral_or_transparent(rgba: &[u8], idx: usize) -> bool {
        let r = rgba[idx] as i32;
        let g = rgba[idx + 1] as i32;
        let b = rgba[idx + 2] as i32;
        let a = rgba[idx + 3] as i32;
        if a <= 38 {
            return true;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let chroma = max_c - min_c;
        // 纯白/亮灰底框 (min >= 165, chroma <= 26)，或半透明抗锯齿灰白外沿 (a < 238, min >= 78, chroma <= 28)
        (chroma <= 26 && min_c >= 165) || (a < 238 && chroma <= 28 && min_c >= 78)
    }

    fn is_visible_white_plate(rgba: &[u8], idx: usize) -> bool {
        let r = rgba[idx] as i32;
        let g = rgba[idx + 1] as i32;
        let b = rgba[idx + 2] as i32;
        let a = rgba[idx + 3] as i32;
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        a > 38 && (max_c - min_c) <= 26 && min_c >= 175
    }

    // 沿四条边向内发射扫描线，找到每个方向第一个非透明像素（跳过图标四周的透明留白），检测外圈是否为白色/浅灰底板
    let mut first_hit_white = 0usize;
    let mut first_hit_total = 0usize;
    for x in 0..w {
        for y in 0..(h / 3) {
            let idx = (y * w + x) * 4;
            if rgba[idx + 3] > 45 {
                first_hit_total += 1;
                if is_outer_neutral_or_transparent(rgba, idx) {
                    first_hit_white += 1;
                }
                break;
            }
        }
        for y in ((h * 2 / 3)..h).rev() {
            let idx = (y * w + x) * 4;
            if rgba[idx + 3] > 45 {
                first_hit_total += 1;
                if is_outer_neutral_or_transparent(rgba, idx) {
                    first_hit_white += 1;
                }
                break;
            }
        }
    }
    for y in 0..h {
        for x in 0..(w / 3) {
            let idx = (y * w + x) * 4;
            if rgba[idx + 3] > 45 {
                first_hit_total += 1;
                if is_outer_neutral_or_transparent(rgba, idx) {
                    first_hit_white += 1;
                }
                break;
            }
        }
        for x in ((w * 2 / 3)..w).rev() {
            let idx = (y * w + x) * 4;
            if rgba[idx + 3] > 45 {
                first_hit_total += 1;
                if is_outer_neutral_or_transparent(rgba, idx) {
                    first_hit_white += 1;
                }
                break;
            }
        }
    }

    // 统计是否包含可见的彩色/深色中心主体（避免把纯白色单色图标整张掏空）
    let mut colored_core_pixels = 0usize;
    for p in 0..(w * h) {
        let idx = p * 4;
        if rgba[idx + 3] > 80 && !is_outer_neutral_or_transparent(rgba, idx) {
            colored_core_pixels += 1;
        }
    }
    if first_hit_total == 0 || first_hit_white * 4 < first_hit_total || colored_core_pixels < 16 {
        return;
    }

    // 1. 从画布四边全周界启动 8-连通 Flood-Fill，穿过外围透明留白、外圈抗锯齿灰边与整块白色圆角底板，直达中心彩色图标边缘（不设人工距离上限）
    let mut visited = vec![false; w * h];
    let mut stack = Vec::with_capacity(w * 4);
    for x in 0..w {
        for y in [0, h - 1] {
            let p = y * w + x;
            if !visited[p] && is_outer_neutral_or_transparent(rgba, p * 4) {
                visited[p] = true;
                stack.push((x, y));
            }
        }
    }
    for y in 0..h {
        for x in [0, w - 1] {
            let p = y * w + x;
            if !visited[p] && is_outer_neutral_or_transparent(rgba, p * 4) {
                visited[p] = true;
                stack.push((x, y));
            }
        }
    }

    let mut stripped_white_count = 0usize;
    while let Some((x, y)) = stack.pop() {
        let idx = (y * w + x) * 4;
        if is_visible_white_plate(rgba, idx) {
            stripped_white_count += 1;
        }
        rgba[idx] = 0;
        rgba[idx + 1] = 0;
        rgba[idx + 2] = 0;
        rgba[idx + 3] = 0;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx >= 0 && nx < w as i32 && ny >= 0 && ny < h as i32 {
                    let (ux, uy) = (nx as usize, ny as usize);
                    let np = uy * w + ux;
                    if !visited[np] && is_outer_neutral_or_transparent(rgba, np * 4) {
                        visited[np] = true;
                        stack.push((ux, uy));
                    }
                }
            }
        }
    }

    // 2. 两轮边缘去白边（De-haloing / Color Decontamination）：彻底消除彩色主体与原白底交界处的 1~2px 抗锯齿白圈残留
    for _pass in 0..2 {
        let snapshot = rgba.to_vec();
        for y in 0..h {
            for x in 0..w {
                let p = y * w + x;
                let idx = p * 4;
                let a = snapshot[idx + 3] as i32;
                if a == 0 {
                    continue;
                }
                let mut transparent_neighbors = 0usize;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || nx >= w as i32 || ny < 0 || ny >= h as i32 {
                            transparent_neighbors += 1;
                        } else {
                            let nidx = (ny as usize * w + nx as usize) * 4;
                            if snapshot[nidx + 3] <= 24 {
                                transparent_neighbors += 1;
                            }
                        }
                    }
                }
                if transparent_neighbors > 0 {
                    let r = snapshot[idx] as i32;
                    let g = snapshot[idx + 1] as i32;
                    let b = snapshot[idx + 2] as i32;
                    let max_c = r.max(g).max(b);
                    let min_c = r.min(g).min(b);
                    let chroma = max_c - min_c;
                    // 若处于外轮廓边缘且几乎无色相（残留灰白边）或孤立悬浮像素，直接透明化
                    if (chroma <= 34 && min_c >= 135) || (transparent_neighbors >= 5 && chroma <= 42) {
                        rgba[idx] = 0;
                        rgba[idx + 1] = 0;
                        rgba[idx + 2] = 0;
                        rgba[idx + 3] = 0;
                    } else if min_c >= 115 && chroma > 34 {
                        // 对带色相但混入了白色背景的边缘像素做去白底反预乘（Un-matte White），保留纯净彩色并柔化边缘透明度
                        let white_ratio = (min_c as f32 / 255.0).clamp(0.0, 0.85);
                        let inv = (1.0 - white_ratio).max(0.15);
                        rgba[idx] = (((r as f32 - min_c as f32 * 0.82).max(0.0)) / inv).clamp(0.0, 255.0) as u8;
                        rgba[idx + 1] = (((g as f32 - min_c as f32 * 0.82).max(0.0)) / inv).clamp(0.0, 255.0) as u8;
                        rgba[idx + 2] = (((b as f32 - min_c as f32 * 0.82).max(0.0)) / inv).clamp(0.0, 255.0) as u8;
                        rgba[idx + 3] = ((a as f32) * (1.0 - white_ratio * 0.68)).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }

    // 3. 若剥离外圈大白底框后中心图标有效包围盒偏小（例如只占中间 55%），自动居中放大至 88% 画幅，使图标饱满清晰
    if stripped_white_count > (w * h / 10) {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
        for y in 0..h {
            for x in 0..w {
                if rgba[(y * w + x) * 4 + 3] > 32 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if max_x > min_x && max_y > min_y {
            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            let max_dim = bw.max(bh);
            if max_dim >= 12 && max_dim * 100 < w * 80 {
                if let Some(full_img) = image::RgbaImage::from_raw(w as u32, h as u32, rgba.to_vec()) {
                    let sub = image::imageops::crop_imm(&full_img, min_x as u32, min_y as u32, bw as u32, bh as u32).to_image();
                    let target_dim = ((w as f32 * 0.88).round() as u32).clamp(16, w as u32);
                    let scaled_w = ((bw as f32 / max_dim as f32) * target_dim as f32).round().max(1.0) as u32;
                    let scaled_h = ((bh as f32 / max_dim as f32) * target_dim as f32).round().max(1.0) as u32;
                    let resized = image::imageops::resize(&sub, scaled_w, scaled_h, image::imageops::FilterType::Lanczos3);
                    rgba.fill(0);
                    let off_x = (w as u32).saturating_sub(scaled_w) / 2;
                    let off_y = (h as u32).saturating_sub(scaled_h) / 2;
                    for sy in 0..scaled_h {
                        for sx in 0..scaled_w {
                            let dx = (off_x + sx) as usize;
                            let dy = (off_y + sy) as usize;
                            if dx < w && dy < h {
                                let p = resized.get_pixel(sx, sy).0;
                                let dst = (dy * w + dx) * 4;
                                rgba[dst..dst + 4].copy_from_slice(&p);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn file_icon(_path: &Path) -> Option<ColorImage> {
    None
}

// ---------------------------------------------------------------
// 本机已安装软件与运行时通知 Logo 提取器（不内置第三方通知图标）
// ---------------------------------------------------------------

/// O+ / OPPO Connect 本身的标识：不得将其官方图标用作通知来源图标。
pub fn is_excluded_oppo_app(app_id: &str, app_name: &str) -> bool {
    let low_id = app_id.trim().to_ascii_lowercase();
    let low_name = app_name.trim().to_ascii_lowercase();
    if low_id.starts_with("oppo-mirror:") {
        let pkg = low_id.trim_start_matches("oppo-mirror:");
        return pkg == "com.oplus.devicespace";
    }
    low_id == "com.oplus.devicespace"
        || low_id.contains("oplus.devicespace")
        || low_id.contains("o+connect")
        || low_id.contains("o+ connect")
        || low_id.contains("oppo connect")
        || low_id.contains("heytap")
        || low_name.contains("o+ connect")
        || low_name.contains("o+connect")
        || low_name.contains("oppo 互联")
        || low_name.contains("oppo connect")
        || low_name.contains("跨屏互联")
}

#[cfg(windows)]
fn resolve_local_app_icon_image(app_id: &str, app_name: &str) -> Option<ColorImage> {
    if is_excluded_oppo_app(app_id, app_name) {
        return None;
    }
    use windows::{
        core::{PCWSTR, PWSTR},
        Win32::{
            Foundation::CloseHandle,
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                    TH32CS_SNAPPROCESS,
                },
                Registry::{
                    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
                },
                Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
        },
    };

    let s = format!("{} {}", app_id, app_name).to_lowercase();

    // Antigravity 优先读取本机软件自带的彩色原版图标（与岛上 AI 状态图标保持完全一致）
    if s.contains("antigravity") || s.split(|c: char| !c.is_alphanumeric()).any(|w| w == "agy") {
        if let Some(img) = load_antigravity_software_icon_image(64) {
            return Some(img);
        }
    }

    // 1. 先查已记忆的 app_paths
    let cfg = crate::auralsle_ai_status::config::get();
    for (k, p) in &cfg.app_paths {
        let kl = k.to_lowercase();
        if (!kl.is_empty() && token_or_exact_match(&s, &kl))
            || (!app_name.is_empty() && stem_matches_keyword(&kl, &app_name.to_lowercase()))
        {
            let pb = PathBuf::from(p);
            if pb.exists() {
                if let Some(img) = shell_icon(&pb) {
                    if !is_generic_windows_exe_icon(img.as_raw(), img.size[0], img.size[1]) {
                        return Some(img);
                    }
                }
            }
        }
    }

    // 2. 匹配候选进程可执行文件名与搜索关键字
    let mut exe_candidates: Vec<String> = Vec::new();
    let mut lnk_keywords: Vec<String> = Vec::new();
    if !app_name.trim().is_empty() {
        lnk_keywords.push(app_name.trim().to_lowercase());
    }
    for tok in app_id
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|t| t.len() >= 3)
    {
        let tl = tok.to_lowercase();
        if !matches!(tl.as_str(), "com" | "exe" | "app" | "cn" | "org" | "net" | "microsoft" | "windows" | "desktop" | "connect" | "service" | "client" | "helper") {
            exe_candidates.push(format!("{tl}.exe"));
            lnk_keywords.push(tl);
        }
    }
    if s.contains("wechat") || s.contains("weixin") || s.contains("微信") {
        exe_candidates.insert(0, "weixin.exe".into());
        exe_candidates.insert(1, "wechat.exe".into());
        lnk_keywords.push("微信".into());
        lnk_keywords.push("wechat".into());
    }
    if s.contains("qq") || s.contains("tim") {
        exe_candidates.insert(0, "qq.exe".into());
        exe_candidates.insert(1, "tim.exe".into());
        lnk_keywords.push("qq".into());
    }
    if s.contains("workbuddy") || s.contains("codebuddy") {
        exe_candidates.insert(0, "workbuddy.exe".into());
        exe_candidates.insert(1, "codebuddy.exe".into());
        lnk_keywords.push("workbuddy".into());
        lnk_keywords.push("codebuddy".into());
    }
    if s.contains("antigravity") {
        exe_candidates.insert(0, "antigravity.exe".into());
        lnk_keywords.push("antigravity".into());
    }
    if s.contains("cursor") {
        exe_candidates.insert(0, "cursor.exe".into());
    }
    if should_match_vscode(&s) {
        exe_candidates.push("code.exe".into());
    }
    if s.contains("edge") {
        exe_candidates.insert(0, "msedge.exe".into());
    }
    if s.contains("chrome") {
        exe_candidates.insert(0, "chrome.exe".into());
    }
    if s.contains("dingtalk") || s.contains("钉钉") {
        exe_candidates.insert(0, "dingtalk.exe".into());
    }
    if s.contains("feishu") || s.contains("lark") || s.contains("飞书") {
        exe_candidates.insert(0, "feishu.exe".into());
        exe_candidates.insert(1, "lark.exe".into());
    }
    if s.contains("小黑盒") || s.contains("heybox") || s.contains("xiaoheihe") {
        exe_candidates.insert(0, "heybox.exe".into());
        exe_candidates.insert(1, "xiaoheihe.exe".into());
        exe_candidates.insert(2, "max+.exe".into());
        lnk_keywords.push("小黑盒".into());
        lnk_keywords.push("heybox".into());
    }
    if s.contains("steam") {
        exe_candidates.insert(0, "steam.exe".into());
        lnk_keywords.push("steam".into());
    }
    if s.contains("云服务") || s.contains("onedrive") || s.contains("网盘") || s.contains("cloud") {
        exe_candidates.insert(0, "onedrive.exe".into());
        exe_candidates.insert(1, "baidunetdisk.exe".into());
        exe_candidates.insert(2, "aliyundrive.exe".into());
        lnk_keywords.push("云服务".into());
        lnk_keywords.push("onedrive".into());
    }
    if s.contains("网易云") || s.contains("cloudmusic") {
        exe_candidates.insert(0, "cloudmusic.exe".into());
        lnk_keywords.push("网易云".into());
    }
    if s.contains("qq音乐") || s.contains("qqmusic") {
        exe_candidates.insert(0, "qqmusic.exe".into());
        lnk_keywords.push("qq音乐".into());
    }
    if s.contains("哔哩") || s.contains("bilibili") {
        exe_candidates.insert(0, "bilibili.exe".into());
        lnk_keywords.push("哔哩哔哩".into());
        lnk_keywords.push("bilibili".into());
    }

    // 3. 扫描当前正在运行的本机进程，直接取其真实 .exe 图标
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snap, &mut entry).is_ok();
            while ok {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                let stem = exe_name.trim_end_matches(".exe");
                let hit = exe_candidates.iter().any(|c| c == &exe_name)
                    || (stem.len() >= 3
                        && lnk_keywords
                            .iter()
                            .any(|k| stem_matches_keyword(stem, k)));
                if hit && entry.th32ProcessID != 0 {
                    if let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                        let mut buf = [0u16; 2048];
                        let mut sz = buf.len() as u32;
                        let got = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut sz).is_ok();
                        let _ = CloseHandle(proc);
                        if got && sz > 0 {
                            let full = PathBuf::from(String::from_utf16_lossy(&buf[..sz as usize]));
                            if let Some(img) = shell_icon(&full) {
                                if !is_generic_windows_exe_icon(img.as_raw(), img.size[0], img.size[1]) {
                                    let _ = CloseHandle(snap);
                                    return Some(img);
                                }
                            }
                        }
                    }
                }
                ok = Process32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }

    // 4. 查注册表 App Paths 与微信/QQ 安装目录
    let reg_str = |root: HKEY, subkey: &str, val_name: Option<&str>| -> Option<String> {
        let k_wide: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
        let v_wide: Vec<u16> = val_name.map(|v| v.encode_utf16().chain(Some(0)).collect()).unwrap_or_default();
        let mut data = [0u16; 2048];
        let mut size = (data.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                root,
                PCWSTR(k_wide.as_ptr()),
                if v_wide.is_empty() { PCWSTR::null() } else { PCWSTR(v_wide.as_ptr()) },
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
        }
        let len = data.iter().position(|&c| c == 0).unwrap_or(data.len());
        Some(String::from_utf16_lossy(&data[..len]))
    };

    if s.contains("wechat") || s.contains("weixin") || s.contains("微信") {
        for (sub, exe) in [
            ("Software\\Tencent\\Weixin", "Weixin.exe"),
            ("Software\\Tencent\\WeChat", "WeChat.exe"),
        ] {
            if let Some(dir) = reg_str(HKEY_CURRENT_USER, sub, Some("InstallPath")) {
                let p = PathBuf::from(dir.trim_matches('"')).join(exe);
                if let Some(img) = shell_icon(&p) {
                    return Some(img);
                }
            }
        }
    }

    // 4a. 直接查询 Windows 通知中心注册表 AppUserModelId 下的原生高清 IconUri（支持 UWP / PWA / 桌面通知应用直接读取高清 PNG/ICO）
    if !app_id.trim().is_empty() {
        let aumid_sub = format!("Software\\Classes\\AppUserModelId\\{}", app_id.trim());
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            if let Some(icon_uri) = reg_str(root, &aumid_sub, Some("IconUri")) {
                let clean = icon_uri.trim().trim_matches('"').trim_start_matches("file:///").replace('/', "\\");
                let pb = PathBuf::from(&clean);
                if pb.is_file() {
                    if let Ok(bytes) = std::fs::read(&pb) {
                        if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                            let mut rgba = dyn_img.thumbnail(64, 64).to_rgba8();
                            let (iw, ih) = (rgba.width() as usize, rgba.height() as usize);
                            strip_icon_white_outer_mask(rgba.as_mut(), iw, ih);
                            return Some(ColorImage::from_rgba_unmultiplied([iw, ih], rgba.as_raw()));
                        }
                    }
                    if let Some(img) = shell_icon(&pb) {
                        return Some(img);
                    }
                }
            }
        }
    }

    // 4b. 扫描 Windows 注册表 Uninstall 列表（匹配 DisplayName 提取 DisplayIcon 原生高清软件图标）
    if let Some(img) = find_icon_from_uninstall_registry(&lnk_keywords) {
        return Some(img);
    }

    for cand in &exe_candidates {
        let sub = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{cand}");
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            if let Some(raw) = reg_str(root, &sub, None) {
                let clean = raw.trim().trim_matches('"').split(',').next().unwrap_or("").trim();
                let pb = PathBuf::from(clean);
                if pb.exists() {
                    if let Some(img) = shell_icon(&pb) {
                        return Some(img);
                    }
                }
            }
        }
    }

    // 5. 扫描开始菜单快捷方式目录（.lnk 文件用 SHGetFileInfoW 可直接提取目标软件真实图标）
    let mut start_dirs = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        start_dirs.push(PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Ok(progdata) = std::env::var("PROGRAMDATA") {
        start_dirs.push(PathBuf::from(progdata).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Ok(userprofile) = std::env::var("USERPROFILE") {
        start_dirs.push(PathBuf::from(userprofile).join("Desktop"));
    }
    if let Ok(localapp) = std::env::var("LOCALAPPDATA") {
        start_dirs.push(PathBuf::from(localapp).join("Programs"));
    }
    for dir in start_dirs {
        if let Some(found) = find_matching_lnk(&dir, &lnk_keywords, 0) {
            if let Some(img) = shell_icon(&found) {
                if !is_generic_windows_exe_icon(img.as_raw(), img.size[0], img.size[1]) {
                    return Some(img);
                }
            }
        }
    }

    None
}

#[cfg(windows)]
fn find_icon_from_uninstall_registry(keywords: &[String]) -> Option<ColorImage> {
    use windows::{
        core::{PCWSTR, PWSTR},
        Win32::System::Registry::{
            RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
        },
    };
    if keywords.is_empty() {
        return None;
    }
    let read_sz = |hkey: HKEY, sub: &[u16], val: &str| -> Option<String> {
        let vw: Vec<u16> = val.encode_utf16().chain(Some(0)).collect();
        let mut buf = [0u16; 1024];
        let mut sz = (buf.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                hkey,
                PCWSTR(sub.as_ptr()),
                PCWSTR(vw.as_ptr()),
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

    for (root, base_path) in [
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ] {
        let bw: Vec<u16> = base_path.encode_utf16().chain(Some(0)).collect();
        let mut parent = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(bw.as_ptr()), 0, KEY_READ, &mut parent) }.is_err() {
            continue;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let res = unsafe {
                RegEnumKeyExW(
                    parent,
                    index,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            };
            if res.is_err() {
                break;
            }
            index += 1;
            let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let sub_w: Vec<u16> = sub_name.encode_utf16().chain(Some(0)).collect();
            let disp_name = read_sz(parent, &sub_w, "DisplayName").unwrap_or_default().to_lowercase();
            let sub_low = sub_name.to_lowercase();
            let matched = keywords.iter().any(|k| {
                k.len() >= 2 && (stem_matches_keyword(&disp_name, k) || stem_matches_keyword(&sub_low, k))
            });
            if matched {
                if let Some(raw_icon) = read_sz(parent, &sub_w, "DisplayIcon") {
                    let clean = raw_icon.trim().trim_matches('"').split(',').next().unwrap_or("").trim().trim_matches('"');
                    let pb = PathBuf::from(clean);
                    if pb.is_file() {
                        if let Some(img) = shell_icon(&pb) {
                            if !is_generic_windows_exe_icon(img.as_raw(), img.size[0], img.size[1]) {
                                unsafe { let _ = RegCloseKey(parent); }
                                return Some(img);
                            }
                        }
                    }
                }
            }
        }
        unsafe { let _ = RegCloseKey(parent); }
    }
    None
}

#[cfg(windows)]
fn find_matching_lnk(dir: &Path, keywords: &[String], depth: usize) -> Option<PathBuf> {
    if depth > 4 || keywords.is_empty() {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !ext.eq_ignore_ascii_case("lnk") && !ext.eq_ignore_ascii_case("exe") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !stem.is_empty() && keywords.iter().any(|k| stem_matches_keyword(&stem, k)) {
            return Some(path);
        }
    }
    for sub in subdirs {
        if let Some(hit) = find_matching_lnk(&sub, keywords, depth + 1) {
            return Some(hit);
        }
    }
    None
}

/// 判断文本中是否包含独立词元（按非字母数字字符切分，避免 `"code"` 误匹配 `"codex"` / `"opencode"`）。
fn contains_word_token(haystack: &str, token: &str) -> bool {
    haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == token)
}

fn token_or_exact_match(haystack: &str, needle: &str) -> bool {
    if needle.len() >= 6 {
        haystack.contains(needle)
    } else {
        contains_word_token(haystack, needle)
    }
}

/// 判断是否应将应用匹配到 Visual Studio Code (`code.exe`)，显式排除 Codex / OpenCode / ZCode 等 AI 工具。
fn should_match_vscode(low: &str) -> bool {
    if low.contains("codex")
        || low.contains("opencode")
        || low.contains("zcode")
        || low.contains("codebuddy")
        || low.contains("commandcode")
    {
        return false;
    }
    low.contains("vscode")
        || low.contains("visual studio code")
        || low.contains("code.exe")
        || contains_word_token(low, "code")
}

/// 进程名 / Uninstall 项 / 快捷方式关键字匹配：禁止短词干 `"code"` 反向匹配 `"codex"` 等包含 `"code"` 的关键字。
fn stem_matches_keyword(stem: &str, keyword: &str) -> bool {
    let s = stem.trim();
    let k = keyword.trim();
    if s.is_empty() || k.len() < 2 {
        return false;
    }
    if s == k {
        return true;
    }
    if k.len() >= 3 && s.contains(k) {
        return true;
    }
    s.len() >= 6 && k.contains(s)
}

static RUNTIME_APP_LOGOS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, ColorImage>>> =
    std::sync::OnceLock::new();
static RUNTIME_DOMINANT_RGB: std::sync::OnceLock<std::sync::Mutex<HashMap<String, [u8; 3]>>> =
    std::sync::OnceLock::new();
static ASYNC_NATIVE_ICON_IMAGES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Option<ColorImage>>>> =
    std::sync::OnceLock::new();
static ASYNC_NATIVE_ICON_PENDING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();
static ASYNC_ICON_WORKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn sanitize_cache_key(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .take(64)
        .collect()
}

fn aumid_cache_path(app_id: &str) -> Option<PathBuf> {
    let clean = sanitize_cache_key(app_id);
    if clean.is_empty() {
        return None;
    }
    Some(crate::oppo_notify::default_icon_dir().join(format!("aumid-{clean}.png")))
}

fn rgb_to_hsv_u8(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (rf, gf, bf) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let v = max;
    let s = if max <= 1e-9 { 0.0 } else { d / max };
    let h = if d <= 1e-9 {
        0.0
    } else {
        let mut deg = if (max - rf).abs() <= 1e-9 {
            60.0 * (((gf - bf) / d).rem_euclid(6.0))
        } else if (max - gf).abs() <= 1e-9 {
            60.0 * ((bf - rf) / d + 2.0)
        } else {
            60.0 * ((rf - gf) / d + 4.0)
        };
        if deg < 0.0 {
            deg += 360.0;
        }
        deg
    };
    (h, s, v)
}

fn dominant_rgb_from_iter<'a, I>(pixels: I) -> Option<[u8; 3]>
where
    I: Iterator<Item = (u8, u8, u8, u8)>,
{
    const BINS: usize = 24;
    let mut weight = [0.0f64; BINS];
    let mut red = [0.0f64; BINS];
    let mut green = [0.0f64; BINS];
    let mut blue = [0.0f64; BINS];
    let mut opaque = 0usize;
    let mut colored = 0usize;

    for (r, g, b, a) in pixels {
        if a < 128 {
            continue;
        }
        opaque += 1;
        let (h, s, v) = rgb_to_hsv_u8(r, g, b);
        if s < 0.25 || v < 0.25 {
            continue;
        }
        colored += 1;
        let bin = ((h / (360.0 / BINS as f64)) as usize) % BINS;
        let w = s * v;
        weight[bin] += w;
        red[bin] += r as f64 * w;
        green[bin] += g as f64 * w;
        blue[bin] += b as f64 * w;
    }

    let min_colored = ((opaque as f64) * 0.08).ceil() as usize;
    if opaque == 0 || colored < min_colored.max(3) {
        return None;
    }

    let mut best = 0usize;
    let mut most = -1.0f64;
    for b in 0..BINS {
        let sum = weight[(b + BINS - 1) % BINS] + weight[b] + weight[(b + 1) % BINS];
        if sum > most {
            most = sum;
            best = b;
        }
    }

    let mut r_sum = 0.0f64;
    let mut g_sum = 0.0f64;
    let mut b_sum = 0.0f64;
    let mut total = 0.0f64;
    for b in [(best + BINS - 1) % BINS, best, (best + 1) % BINS] {
        r_sum += red[b];
        g_sum += green[b];
        b_sum += blue[b];
        total += weight[b];
    }
    if total <= 1e-9 {
        return None;
    }
    Some([
        (r_sum / total).round().clamp(0.0, 255.0) as u8,
        (g_sum / total).round().clamp(0.0, 255.0) as u8,
        (b_sum / total).round().clamp(0.0, 255.0) as u8,
    ])
}

/// 按 BrimDeck ColorMath.Dominant（HSV 24-bin 邻域加权）提取图标主色；黑白灰/全透明返回 `None`。
pub fn dominant_rgb_from_rgba(rgba: &[u8]) -> Option<[u8; 3]> {
    dominant_rgb_from_iter(
        rgba.chunks_exact(4)
            .map(|px| (px[0], px[1], px[2], px[3])),
    )
}

pub fn dominant_rgb_from_color_image(img: &ColorImage) -> Option<[u8; 3]> {
    dominant_rgb_from_iter(
        img.pixels
            .iter()
            .map(|c| (c.r(), c.g(), c.b(), c.a())),
    )
}

pub fn cache_dominant_rgb(key: &str, rgb: [u8; 3]) {
    let clean = key.trim().to_ascii_lowercase();
    if clean.is_empty() {
        return;
    }
    if let Ok(mut map) = RUNTIME_DOMINANT_RGB
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
    {
        if map.len() >= 512 {
            map.clear();
        }
        map.insert(clean, rgb);
    }
}

pub fn dominant_rgb_for(app_id: &str, app_name: &str) -> Option<[u8; 3]> {
    let id_clean = app_id.trim().to_ascii_lowercase();
    let name_clean = app_name.trim().to_ascii_lowercase();
    let norm_key = format!("{id_clean}:{name_clean}");
    if let Ok(map) = RUNTIME_DOMINANT_RGB
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
    {
        for k in [norm_key.as_str(), id_clean.as_str(), name_clean.as_str()] {
            if !k.is_empty() && k != ":" {
                if let Some(rgb) = map.get(k) {
                    return Some(*rgb);
                }
            }
        }
    }
    if !id_clean.is_empty() {
        if let Some(img) = lookup_runtime_logo(app_id) {
            if let Some(rgb) = dominant_rgb_from_color_image(&img) {
                cache_dominant_rgb(&id_clean, rgb);
                return Some(rgb);
            }
        }
    }
    if let Ok(map) = async_native_icon_images().lock() {
        if let Some(Some(img)) = map.get(&norm_key) {
            if let Some(rgb) = dominant_rgb_from_color_image(img) {
                cache_dominant_rgb(&norm_key, rgb);
                return Some(rgb);
            }
        }
    }
    None
}

/// 缓存运行时从 Windows 通知 `AppInfo.DisplayInfo.GetLogo` 读取到的来源应用图标（仅存于 `%APPDATA%\Auralsle\icon-cache`）。
pub fn register_runtime_logo(app_id: &str, bytes: &[u8]) {
    if bytes.len() < 8 || is_excluded_oppo_app(app_id, "") {
        return;
    }
    let key = app_id.trim().to_ascii_lowercase();
    if key.is_empty() {
        return;
    }
    let Ok(dyn_img) = image::load_from_memory(bytes) else {
        return;
    };
    let rgba = dyn_img.thumbnail(64, 64).to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    if w == 0 || h == 0 {
        return;
    }
    let ci = ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
    if let Some(rgb) = dominant_rgb_from_rgba(rgba.as_raw()) {
        cache_dominant_rgb(&key, rgb);
    }
    if let Ok(mut map) = RUNTIME_APP_LOGOS
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
    {
        map.insert(key, ci);
    }
    if let Some(path) = aumid_cache_path(app_id) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, bytes);
    }
}

fn lookup_runtime_logo(app_id: &str) -> Option<ColorImage> {
    let key = app_id.trim().to_ascii_lowercase();
    if key.is_empty() || is_excluded_oppo_app(app_id, "") {
        return None;
    }
    if let Ok(map) = RUNTIME_APP_LOGOS
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
    {
        if let Some(img) = map.get(&key) {
            return Some(img.clone());
        }
    }
    let path = aumid_cache_path(app_id)?;
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba = dyn_img.thumbnail(64, 64).to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let ci = ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
    if let Some(rgb) = dominant_rgb_from_color_image(&ci) {
        cache_dominant_rgb(&key, rgb);
    }
    if let Ok(mut map) = RUNTIME_APP_LOGOS
        .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
        .lock()
    {
        map.insert(key, ci.clone());
    }
    Some(ci)
}

fn async_native_icon_images() -> &'static std::sync::Mutex<HashMap<String, Option<ColorImage>>> {
    ASYNC_NATIVE_ICON_IMAGES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn async_native_icon_pending() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    ASYNC_NATIVE_ICON_PENDING.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// 快速判断指定应用是否已有运行时/本机提取的应用图标（不内置第三方图标资源）。
pub fn has_ready_native_icon(ctx: &egui::Context, app_id: &str, app_name: &str) -> Option<egui::TextureHandle> {
    let native_tex_key = egui::Id::new(("auralsle_native_icon_fast_v31", app_id, app_name));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(native_tex_key)) {
        return Some(tex);
    }
    let tex = extract_app_icon_texture(ctx, app_id, app_name)?;
    ctx.data_mut(|d| d.insert_temp(native_tex_key, tex.clone()));
    Some(tex)
}

pub fn extract_app_icon_texture(
    ctx: &egui::Context,
    app_id: &str,
    app_name: &str,
) -> Option<egui::TextureHandle> {
    if is_excluded_oppo_app(app_id, app_name) {
        return None;
    }
    let norm_key = format!(
        "{}:{}",
        app_id.trim().to_ascii_lowercase(),
        app_name.trim().to_ascii_lowercase()
    );
    let native_tex_key = egui::Id::new(("auralsle_native_icon_tex_v27", norm_key.as_str()));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(native_tex_key)) {
        return Some(tex);
    }

    // 0. 优先使用运行时从 Windows 通知 AppInfo/DisplayInfo/Logo 捕获到的图标
    if let Some(img) = lookup_runtime_logo(app_id) {
        let tex = ctx.load_texture(
            format!("app-runtime-logo-{norm_key}"),
            img,
            egui::TextureOptions::LINEAR,
        );
        crate::skin_paint::mark_colored(tex.id());
        ctx.data_mut(|d| d.insert_temp(native_tex_key, tex.clone()));
        return Some(tex);
    }

    // 1. 若系统未提供通知 Logo，则从用户本机已安装应用后台异步提取图标（不阻塞 UI 线程）
    #[cfg(windows)]
    {
        let resolved_opt = async_native_icon_images()
            .lock()
            .ok()
            .and_then(|map| map.get(&norm_key).cloned());
        match resolved_opt {
            Some(Some(img)) => {
                if let Some(rgb) = dominant_rgb_from_color_image(&img) {
                    cache_dominant_rgb(&norm_key, rgb);
                    if !app_id.trim().is_empty() {
                        cache_dominant_rgb(app_id, rgb);
                    }
                }
                let tex = ctx.load_texture(
                    format!("app-native-icon-{norm_key}"),
                    img,
                    egui::TextureOptions::LINEAR,
                );
                crate::skin_paint::mark_colored(tex.id());
                ctx.data_mut(|d| d.insert_temp(native_tex_key, tex.clone()));
                return Some(tex);
            }
            Some(None) => {}
            None => {
                let should_spawn = async_native_icon_pending()
                    .lock()
                    .ok()
                    .is_some_and(|mut pend| {
                        if pend.contains(&norm_key) {
                            false
                        } else if ASYNC_ICON_WORKERS.load(std::sync::atomic::Ordering::Relaxed) < 2 {
                            pend.insert(norm_key.clone());
                            true
                        } else {
                            false
                        }
                    });
                if should_spawn {
                    ASYNC_ICON_WORKERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let aid = app_id.to_owned();
                    let aname = app_name.to_owned();
                    let k_clone = norm_key.clone();
                    let ctx_clone = ctx.clone();
                    let _ = std::thread::Builder::new()
                        .name("auralsle-app-icon".into())
                        .spawn(move || {
                            let img = resolve_local_app_icon_image(&aid, &aname);
                            if let Ok(mut map) = async_native_icon_images().lock() {
                                map.insert(k_clone, img);
                            }
                            ASYNC_ICON_WORKERS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                            ctx_clone.request_repaint();
                        });
                }
            }
        }
    }

    None
}

/// 将任意透明背景图标裁切到紧凑边界并按 8% 安全留白居中缩放为目标正方形尺寸。
pub(crate) fn crop_and_resize_rgba(rgba: &image::RgbaImage, target_px: u32) -> Option<ColorImage> {
    let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    for (x, y, px) in rgba.enumerate_pixels() {
        if px[3] > 12 {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if min_x > max_x || min_y > max_y {
        return None;
    }
    let crop_w = max_x - min_x + 1;
    let crop_h = max_y - min_y + 1;
    let side = crop_w.max(crop_h);
    let pad = ((side as f32) * 0.08).round() as u32;
    let canvas = (side + pad * 2).max(1);
    let mut square = image::RgbaImage::new(canvas, canvas);
    let dx = pad + (side - crop_w) / 2;
    let dy = pad + (side - crop_h) / 2;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = *rgba.get_pixel(x, y);
            square.put_pixel(dx + (x - min_x), dy + (y - min_y), p);
        }
    }
    let px = target_px.max(16);
    let resized = image::imageops::resize(&square, px, px, image::imageops::FilterType::Lanczos3);
    Some(ColorImage::from_rgba_unmultiplied(
        [px as usize, px as usize],
        resized.as_raw(),
    ))
}

#[allow(dead_code)]
pub(crate) fn crop_and_resize_icon_rgba(bytes: &[u8], target_px: u32) -> Option<ColorImage> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    crop_and_resize_rgba(&rgba, target_px)
}

#[cfg(windows)]
fn is_antigravity_root(dir: &Path) -> bool {
    dir.is_dir()
        && (dir.join("Antigravity.exe").is_file()
            || dir.join("resources").join("app").join("icon.png").is_file()
            || dir
                .join("resources")
                .join("app")
                .join("resources")
                .join("win32")
                .join("code.ico")
                .is_file())
}

#[cfg(windows)]
fn antigravity_dir_from_path(path: &Path) -> Option<PathBuf> {
    if is_antigravity_root(path) {
        return Some(path.to_path_buf());
    }
    if let Some(parent) = path.parent() {
        if is_antigravity_root(parent) {
            return Some(parent.to_path_buf());
        }
        if let Some(grand) = parent.parent() {
            if is_antigravity_root(grand) {
                return Some(grand.to_path_buf());
            }
        }
    }
    None
}

#[cfg(windows)]
fn find_antigravity_install_dir() -> Option<PathBuf> {
    use windows::{
        core::PWSTR,
        Win32::{
            Foundation::CloseHandle,
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                    TH32CS_SNAPPROCESS,
                },
                Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
        },
    };

    // 1. 已记忆的 app_paths
    let cfg = crate::auralsle_ai_status::config::get();
    for (k, p) in &cfg.app_paths {
        let kl = k.to_ascii_lowercase();
        if kl.contains("antigravity") || kl == "agy" {
            if let Some(dir) = antigravity_dir_from_path(Path::new(p)) {
                return Some(dir);
            }
        }
    }

    // 2. 正在运行的 Antigravity.exe 进程路径
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snap, &mut entry).is_ok();
            while ok {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if exe_name.eq_ignore_ascii_case("antigravity.exe") && entry.th32ProcessID != 0 {
                    if let Ok(proc) =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
                    {
                        let mut buf = [0u16; 2048];
                        let mut sz = buf.len() as u32;
                        let got = QueryFullProcessImageNameW(
                            proc,
                            PROCESS_NAME_WIN32,
                            PWSTR(buf.as_mut_ptr()),
                            &mut sz,
                        )
                        .is_ok();
                        let _ = CloseHandle(proc);
                        if got && sz > 0 {
                            let full =
                                PathBuf::from(String::from_utf16_lossy(&buf[..sz as usize]));
                            if let Some(dir) = antigravity_dir_from_path(&full) {
                                let _ = CloseHandle(snap);
                                return Some(dir);
                            }
                        }
                    }
                }
                ok = Process32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
        }
    }

    // 3. 常见安装目录
    for var in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(var) {
            let base = PathBuf::from(base);
            let candidates = if var == "LOCALAPPDATA" {
                vec![base.join("Programs").join("Antigravity"), base.join("Antigravity")]
            } else {
                vec![base.join("Antigravity")]
            };
            for candidate in candidates {
                if is_antigravity_root(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }

    // 4. PATH 中的 antigravity.exe / antigravity.cmd / agy.cmd
    if let Some(path_var) = std::env::var_os("PATH") {
        for entry in std::env::split_paths(&path_var) {
            if let Some(dir) = antigravity_dir_from_path(&entry) {
                return Some(dir);
            }
            for bin in ["Antigravity.exe", "antigravity.cmd", "agy.cmd"] {
                let candidate = entry.join(bin);
                if candidate.is_file() {
                    if let Some(dir) = antigravity_dir_from_path(&candidate) {
                        return Some(dir);
                    }
                }
            }
        }
    }

    None
}

#[cfg(windows)]
fn discover_antigravity_icon_rgba() -> Option<image::RgbaImage> {
    let dir = find_antigravity_install_dir()?;
    let candidates = [
        dir.join("resources").join("app").join("icon.png"),
        dir.join("resources")
            .join("app")
            .join("resources")
            .join("win32")
            .join("code.ico"),
    ];
    for asset in candidates {
        if asset.is_file() {
            if let Ok(bytes) = std::fs::read(&asset) {
                if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                    return Some(dyn_img.to_rgba8());
                }
            }
        }
    }
    let exe = dir.join("Antigravity.exe");
    if exe.is_file() {
        if let Some(img) = shell_icon(&exe) {
            let [w, h] = img.size;
            let raw: Vec<u8> = img
                .pixels
                .iter()
                .flat_map(|c| c.to_srgba_unmultiplied())
                .collect();
            if !is_generic_windows_exe_icon(&raw, w, h) {
                if let Some(rgba) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    return Some(rgba);
                }
            }
        }
    }
    None
}

/// 直接读取本机已安装的 Gemini Antigravity 软件官方图标，在测试或非 Windows 下返回 None。
pub fn load_antigravity_software_icon_image(target_px: u32) -> Option<ColorImage> {
    if cfg!(test) {
        return None;
    }
    #[cfg(not(windows))]
    {
        let _ = target_px;
        None
    }
    #[cfg(windows)]
    {
        use std::sync::{Mutex, OnceLock};
        use std::time::{Duration, Instant};

        static CACHE: OnceLock<Mutex<Option<(Instant, Option<image::RgbaImage>)>>> =
            OnceLock::new();
        let lock = CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = lock.lock() {
            if let Some((checked_at, cached)) = guard.as_ref() {
                if let Some(rgba) = cached {
                    return crop_and_resize_rgba(rgba, target_px);
                }
                if checked_at.elapsed() < Duration::from_secs(30) {
                    return None;
                }
            }
        }

        let discovered = discover_antigravity_icon_rgba();
        if let Ok(mut guard) = lock.lock() {
            *guard = Some((Instant::now(), discovered.clone()));
        }
        discovered.and_then(|rgba| crop_and_resize_rgba(&rgba, target_px))
    }
}


// ──────────────────────────────────────────────────────────────────────────────
// BrimDeck Agent 图标三级提取管线（AgentApps.cs + AgentIcons.cs + NoticeIcons.cs）
// 优先级：1) Start Menu AUMID (`shell:AppsFolder\<aumid>` -> IShellItemImageFactory)
//        2) CLI 程序自身图标 (`exe:<path>` -> thumbnail / shell_icon)
//        3) 内置 BrimDeck 官方 PNG (`assets/agents/<id>.png`)
// 特例：codex 跳过 AUMID 直接使用内置白底黑标 PNG，防止浅色主题隐身。
// ──────────────────────────────────────────────────────────────────────────────

fn brim_agent_aumids(harness_id: &str) -> &'static [&'static str] {
    match harness_id {
        "claude" => &["Claude_pzs8sxrjxfjjc!Claude"],
        "codex" => &[], // 遵循 BrimDeck AgentIcons.cs：桌面端 Start Menu 图标为纯白透明标，直接使用内置 PNG
        "cursor" => &["Anysphere.Cursor"],
        "antigravity" => &["electron.app.Antigravity", "Google.AntigravityIDE"],
        "qoder" => &["com.qoder.app", "AlibabaCloud.Qoder"],
        "qoder-cn" => &["com.qodercn.app", "AlibabaCloud.QoderCN"],
        "kimi" => &["com.kimi.code.desktop"],
        "trae" => &["ByteDance.Trae"],
        "trae-cn" => &["ByteDance.TraeCN"],
        "opencode" => &["ai.opencode.desktop"],
        "workbuddy" => &["WorkBuddy.WorkBuddy"],
        "workbuddy-ai" => &["WorkBuddy.WorkBuddyAI"],
        "zcode" => &["dev.zcode.app"],
        "mimo" => &["com.xiaomi.mimo.desktop"],
        "commandcode" => &["ai.commandcode.desktop", "electron.app.Command Code"],
        "dsh" => &["com.deepseek.dsh"],
        _ => &[],
    }
}

fn canonical_agent_icon_id(raw: &str) -> &str {
    match raw {
        "claude" | "claude-code" | "claudecode" | "anthropic" => "claude",
        "codex" | "openai-codex" | "openai" => "codex",
        "cursor" => "cursor",
        "antigravity" | "agy" => "antigravity",
        "workbuddy" | "workbuddy-ai" | "codebuddy" => "workbuddy",
        "dsh" | "deepseek" | "deepseek-harness" | "deepseekharness" => "dsh",
        "opencode" | "opencode-go" | "opencodego" => "opencode",
        "kimi" | "kimi-api" | "kimi-platform" => "kimi",
        "qoder" => "qoder",
        "qoder-cn" | "qodercn" => "qoder-cn",
        "trae" => "trae",
        "trae-cn" | "traecn" => "trae-cn",
        "zcode" => "zcode",
        "mimo" => "mimo",
        "commandcode" => "commandcode",
        "doubao" | "dola" | "豆包" => "doubao",
        other => other,
    }
}

fn brim_agent_bundled_png(harness_id: &str) -> Option<&'static [u8]> {
    match harness_id {
        "claude" => Some(include_bytes!("../assets/agents/claude.png")),
        "codex" => Some(include_bytes!("../assets/agents/codex.png")),
        "cursor" => Some(include_bytes!("../assets/agents/cursor.png")),
        "antigravity" => Some(include_bytes!("../assets/agents/antigravity.png")),
        "kimi" => Some(include_bytes!("../assets/agents/kimi.png")),
        "opencode" => Some(include_bytes!("../assets/agents/opencode.png")),
        "commandcode" => Some(include_bytes!("../assets/agents/commandcode.png")),
        "dsh" => Some(include_bytes!("../assets/agents/dsh.png")),
        "doubao" => Some(include_bytes!("../assets/ai-icons/doubao.png")),
        _ => None,
    }
}

#[cfg(windows)]
fn brim_agent_exe_candidates(harness_id: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    match harness_id {
        "codeagent" => {
            if let Ok(pf) = std::env::var("ProgramFiles") {
                out.push(PathBuf::from(pf).join("CodeAgentCLI").join("bin").join("codeagentcli.exe"));
            }
        }
        "qoder" => {
            let base = std::env::var("QODER_CONFIG_DIR")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var("USERPROFILE").ok().map(|h| PathBuf::from(h).join(".qoder")));
            if let Some(b) = base {
                out.push(b.join("bin").join("qodercli").join("qodercli.exe"));
            }
        }
        "qoder-cn" => {
            let base = std::env::var("QODERCN_CONFIG_DIR")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var("USERPROFILE").ok().map(|h| PathBuf::from(h).join(".qoder-cn")));
            if let Some(b) = base {
                out.push(b.join("bin").join("qoderclicn").join("qoderclicn.exe"));
            }
        }
        _ => {}
    }
    out
}

#[cfg(windows)]
fn extract_aumid_shell_icon(aumid: &str, size: i32) -> Option<egui::ColorImage> {
    let parsing_name = format!("shell:AppsFolder\\{aumid}");
    let (w, h, rgba) = thumbnail(Path::new(&parsing_name), size)?;
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }
    // 跳过全透明占位图
    if rgba.chunks_exact(4).all(|px| px[3] < 8) {
        return None;
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

#[cfg(windows)]
fn agent_async_images() -> &'static std::sync::Mutex<std::collections::HashMap<String, Option<egui::ColorImage>>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<egui::ColorImage>>>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(windows)]
fn agent_async_pending() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

fn decode_bundled_agent_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()))
}

/// 按 BrimDeck 方案提取指定 Agent 工具的真实图标纹理：
/// 1) 后台通过 `shell:AppsFolder\<AUMID>` (IShellItemImageFactory) 或 CLI `.exe` 提取本机真实图标；
/// 2) 提取期间或未安装桌面端时，即时回退到内置 BrimDeck 官方 PNG（`assets/agents/<id>.png`）。
pub fn extract_agent_harness_icon(
    ctx: &egui::Context,
    harness_id: &str,
) -> Option<egui::TextureHandle> {
    let raw_id = harness_id.trim().to_ascii_lowercase();
    if raw_id.is_empty() {
        return None;
    }
    let id = canonical_agent_icon_id(&raw_id).to_string();

    #[cfg(windows)]
    {
        let native_key = egui::Id::new(("brim_agent_native_tex_v1", id.as_str()));
        if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(native_key)) {
            return Some(tex);
        }

        let resolved = agent_async_images()
            .lock()
            .ok()
            .and_then(|m| m.get(&id).cloned());
        match resolved {
            Some(Some(img)) => {
                let tex = ctx.load_texture(
                    format!("brim-agent-native-{id}"),
                    img,
                    egui::TextureOptions::LINEAR,
                );
                crate::skin_paint::mark_colored(tex.id());
                ctx.data_mut(|d| d.insert_temp(native_key, tex.clone()));
                return Some(tex);
            }
            Some(None) => {}
            None => {
                let aumids = brim_agent_aumids(&id);
                let exes = brim_agent_exe_candidates(&id);
                if !aumids.is_empty() || !exes.is_empty() {
                    let should_spawn = agent_async_pending()
                        .lock()
                        .ok()
                        .is_some_and(|mut pend| pend.insert(id.clone()));
                    if should_spawn {
                        let id_owned = id.clone();
                        let ctx_clone = ctx.clone();
                        std::thread::spawn(move || {
                            let mut found: Option<egui::ColorImage> = None;
                            for &aumid in brim_agent_aumids(&id_owned) {
                                if let Some(img) = extract_aumid_shell_icon(aumid, 64) {
                                    found = Some(img);
                                    break;
                                }
                            }
                            if found.is_none() {
                                for exe in brim_agent_exe_candidates(&id_owned) {
                                    if exe.exists() {
                                        let img = thumbnail(&exe, 64)
                                            .and_then(|(w, h, rgba)| {
                                                if w > 0 && h > 0 && rgba.len() == w * h * 4 {
                                                    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
                                                } else {
                                                    None
                                                }
                                            })
                                            .or_else(|| shell_icon(&exe));
                                        if let Some(img) = img {
                                            found = Some(img);
                                            break;
                                        }
                                    }
                                }
                            }
                            if let Ok(mut map) = agent_async_images().lock() {
                                map.insert(id_owned.clone(), found);
                            }
                            if let Ok(mut pend) = agent_async_pending().lock() {
                                pend.remove(&id_owned);
                            }
                            ctx_clone.request_repaint();
                        });
                    }
                }
            }
        }
    }

    // 回退到内置 BrimDeck 官方 PNG（立即返回，零闪烁）
    let brand_key = egui::Id::new(("brim_agent_brand_tex_v1", id.as_str()));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(brand_key)) {
        return Some(tex);
    }
    if let Some(bytes) = brim_agent_bundled_png(&id) {
        if let Some(img) = decode_bundled_agent_png(bytes) {
            let tex = ctx.load_texture(
                format!("brim-agent-brand-{id}"),
                img,
                egui::TextureOptions::LINEAR,
            );
            crate::skin_paint::mark_colored(tex.id());
            ctx.data_mut(|d| d.insert_temp(brand_key, tex.clone()));
            return Some(tex);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration,Instant};
    #[test]
    fn oversized_shell_thumbnails_are_reduced_before_upload(){
        let preview=preview_image(1024,512,vec![255;1024*512*4]).unwrap();
        assert_eq!(preview.size,[96,48]);
        assert!(preview.pixels.len()<=96*96,"缩略图插件返回大图时也必须限制单项内存");
    }
    #[test]
    fn slow_preview_keeps_ui_nonblocking_and_requests_bounded(){
        let ctx=egui::Context::default();let mut cache=Cache::default();
        let(started,ready)=mpsc::channel();let(release,blocked)=mpsc::channel();
        cache.start(ctx.clone(),move|_|{
            let _=started.send(());let _=blocked.recv();
            Loaded{image:None,metadata:"文件夹".into()}
        });
        let path=Path::new("blocked-preview");
        assert!(cache.get(&ctx,path).is_none());
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let at=Instant::now();
        for _ in 0..100 {assert!(cache.get(&ctx,path).is_none());}
        assert!(at.elapsed()<Duration::from_millis(200),"慢磁盘或缩略图插件不能阻塞界面");
        assert_eq!(cache.pending.len(),1,"同一文件不能反复排队");
        for i in 0..100{cache.get(&ctx,Path::new(&format!("queued-{i}")));}
        assert!(cache.pending.len()<=9,"在途请求和排队请求必须有上限");
        release.send(()).unwrap();
    }

    #[test]
    fn preview_cache_bounds_textures_and_releases_them_when_cleared(){
        let ctx=egui::Context::default();let mut cache=Cache::default();
        cache.start(ctx.clone(),|_|Loaded{image:Some(ColorImage::new([8,8],egui::Color32::WHITE)),metadata:"1 KB".into()});
        for i in 0..40{
            let path=PathBuf::from(format!("preview-{i}"));let deadline=Instant::now()+Duration::from_secs(2);
            while cache.get(&ctx,&path).is_none(){assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(1));}
        }
        assert_eq!(cache.entries.len(),32);
        assert!(ctx.tex_manager().read().num_allocated()<=33,"滚动大量文件不能无限保留 GPU 缩略图");
        cache.clear();
        assert!(ctx.tex_manager().read().num_allocated()<=1,"清空置物架后应释放缩略图纹理");
    }

    #[test]
    fn excludes_oppo_official_and_never_uses_bundled_third_party_icons() {
        assert!(is_excluded_oppo_app("com.oplus.devicespace", "OPPO 互联"));
        assert!(is_excluded_oppo_app("oppo-mirror:com.oplus.devicespace", "OPPO 互联"));
        assert!(!is_excluded_oppo_app("oppo-mirror:com.tencent.mm", "微信"));
        let ctx = egui::Context::default();
        assert!(extract_app_icon_texture(&ctx, "com.oplus.devicespace", "OPPO 互联").is_none());
        assert!(extract_app_icon_texture(&ctx, "nonexistent.app.id.xyz", "NoSuchApp").is_none());
    }

    #[test]
    fn crop_and_resize_icon_rgba_centers_tight_bounds_with_padding() {
        let mut rgba = image::RgbaImage::new(64, 64);
        for y in 4..24 {
            for x in 36..56 {
                rgba.put_pixel(x, y, image::Rgba([66, 133, 244, 255]));
            }
        }
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();
        let out = crop_and_resize_icon_rgba(&png_bytes, 32).unwrap();
        assert_eq!(out.size, [32, 32]);
        assert!(out.pixels[16 * 32 + 16].a() > 0, "居中区域应保留实体像素");
        assert_eq!(out.pixels[0].a(), 0, "边缘应保留透明留白");
    }

    #[test]
    fn codex_never_matches_vscode_or_short_code_stem() {
        assert!(!should_match_vscode("codex.exe codex"));
        assert!(!should_match_vscode("opencode"));
        assert!(!should_match_vscode("zcode.exe zcode"));
        assert!(should_match_vscode("code.exe visual studio code"));
        assert!(should_match_vscode("vscode"));
        assert!(!stem_matches_keyword("code", "codex"));
        assert!(!stem_matches_keyword("code", "zcode"));
        assert!(stem_matches_keyword("codex", "codex"));
        assert!(stem_matches_keyword("visual studio code", "vscode") == false);
        assert!(stem_matches_keyword("visual studio code", "code"));
    }

    #[test]
    fn dominant_rgb_ignores_gray_and_picks_vivid_hue() {
        let mut gray = vec![0u8; 64 * 4];
        for px in gray.chunks_exact_mut(4) {
            px.copy_from_slice(&[200, 200, 200, 255]);
        }
        assert_eq!(dominant_rgb_from_rgba(&gray), None);

        let mut wechat = vec![0u8; 16 * 4];
        for (idx, px) in wechat.chunks_exact_mut(4).enumerate() {
            if idx < 12 {
                px.copy_from_slice(&[7, 193, 96, 255]);
            } else {
                px.copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let rgb = dominant_rgb_from_rgba(&wechat).expect("应提取微信绿色主色");
        assert!(rgb[1] > rgb[0] && rgb[1] > rgb[2]);
    }
}
