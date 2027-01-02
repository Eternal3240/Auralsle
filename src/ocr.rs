//! 离线原生 Windows OCR 文字识别（WinRT `Windows.Media.Ocr` + `Graphics.Imaging`）。
//!
//! 仅在用户主动点击剪贴板图片卡片上的「OCR」/「OCR译」按钮时按需在后台线程执行，
//! 零常驻内存占用、零联网依赖。

use std::path::Path;

/// 识别本地 PNG/位图文件中的文字并按行拼接返回。
#[cfg(windows)]
pub fn recognize_png_file(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("图片文件不存在或已清理：{}", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取图片失败：{e}"))?;
    if bytes.is_empty() {
        return Err("图片文件内容为空".to_string());
    }
    recognize_image_bytes(&bytes)
}

#[cfg(not(windows))]
pub fn recognize_png_file(_path: &Path) -> Result<String, String> {
    Err("当前平台暂不支持原生离线 OCR".to_string())
}

#[cfg(not(windows))]
pub fn recognize_image_bytes(_bytes: &[u8]) -> Result<String, String> {
    Err("当前平台暂不支持原生离线 OCR".to_string())
}

#[cfg(windows)]
pub fn recognize_image_bytes(bytes: &[u8]) -> Result<String, String> {
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    unsafe {
        if let Err(err) = RoInitialize(RO_INIT_MULTITHREADED) {
            if err.code() != RPC_E_CHANGED_MODE {
                return Err(format!("初始化 Windows WinRT OCR 环境失败：{err}"));
            }
        }
    }

    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| format!("创建内存流失败：{e}"))?;
    let writer = DataWriter::CreateDataWriter(&stream)
        .map_err(|e| format!("写入图片流失败：{e}"))?;
    writer
        .WriteBytes(bytes)
        .map_err(|e| format!("填充图片字节失败：{e}"))?;
    let _ = writer
        .StoreAsync()
        .map_err(|e| format!("提交图片字节失败：{e}"))?
        .get()
        .map_err(|e| format!("等待写入图片字节失败：{e}"))?;
    let _ = writer
        .FlushAsync()
        .map_err(|e| format!("刷新图片流失败：{e}"))?
        .get()
        .map_err(|e| format!("等待刷新图片流失败：{e}"))?;
    let _ = writer.DetachStream();
    stream.Seek(0).map_err(|e| format!("重置图片流位置失败：{e}"))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| format!("创建位图解码器失败：{e}"))?
        .get()
        .map_err(|e| format!("解码图片失败：{e}"))?;
    let raw_bitmap = decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| format!("读取位图像素失败：{e}"))?
        .get()
        .map_err(|e| format!("获取位图失败：{e}"))?;

    let bitmap = if raw_bitmap.BitmapPixelFormat().ok() == Some(BitmapPixelFormat::Bgra8)
        && raw_bitmap.BitmapAlphaMode().ok() == Some(BitmapAlphaMode::Premultiplied)
    {
        raw_bitmap
    } else {
        SoftwareBitmap::ConvertWithAlpha(
            &raw_bitmap,
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(|e| format!("转换位图像素格式失败：{e}"))?
    };

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| {
            Language::CreateLanguage(&HSTRING::from("zh-Hans-CN"))
                .and_then(|lang| OcrEngine::TryCreateFromLanguage(&lang))
        })
        .or_else(|_| {
            Language::CreateLanguage(&HSTRING::from("en-US"))
                .and_then(|lang| OcrEngine::TryCreateFromLanguage(&lang))
        })
        .map_err(|e| format!("系统未安装可用的 Windows OCR 语言包：{e}"))?;

    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("启动 OCR 识别失败：{e}"))?
        .get()
        .map_err(|e| format!("OCR 识别执行失败：{e}"))?;

    let mut lines_out = Vec::new();
    if let Ok(lines) = result.Lines() {
        for line in lines {
            if let Ok(txt) = line.Text() {
                let s = txt.to_string_lossy();
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    lines_out.push(trimmed.to_string());
                }
            }
        }
    }
    if lines_out.is_empty() {
        if let Ok(txt) = result.Text() {
            let trimmed = txt.to_string_lossy().trim().to_string();
            if !trimmed.is_empty() {
                return Ok(trimmed);
            }
        }
        return Err("未在图片中识别到可读文字".to_string());
    }
    Ok(lines_out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_returns_clear_error() {
        let missing = std::env::temp_dir().join(format!(
            "auralsle-ocr-missing-{}-{}.png",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let err = recognize_png_file(&missing).unwrap_err();
        assert!(!err.trim().is_empty());
    }
}
