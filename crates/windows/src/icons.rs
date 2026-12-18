use super::*;
use base64::Engine;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

/// 路径只取自已识别的本地进程。转为 32 像素 PNG 后立即释放图标、位图和设备上下文。
pub fn app_icon(pid: u32, key: &str) -> Option<String> {
    let path = image_path(&process_handle(pid).ok()?)?;
    if ttg_core::app_key(&path.file_name()?.to_string_lossy()) != key
        || path.to_string_lossy().starts_with(r"\\")
    {
        return None;
    }
    let path = wide(&path.to_string_lossy());
    let mut pixels = [0u8; 32 * 32 * 4];
    unsafe {
        let mut info = SHFILEINFOW::default();
        if SHGetFileInfoW(
            path.as_ptr(),
            0,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        ) == 0
        {
            return None;
        }
        let icon = info.hIcon;
        let dc = CreateCompatibleDC(null_mut());
        let mut bits = null_mut();
        let mut bitmap = BITMAPINFO::default();
        bitmap.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bitmap.bmiHeader.biWidth = 32;
        bitmap.bmiHeader.biHeight = -32;
        bitmap.bmiHeader.biPlanes = 1;
        bitmap.bmiHeader.biBitCount = 32;
        let image = CreateDIBSection(dc, &bitmap, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !image.is_null() && !bits.is_null() && !dc.is_null() {
            let prior = SelectObject(dc, image);
            DrawIconEx(dc, 0, 0, icon, 32, 32, 0, null_mut(), DI_NORMAL);
            GdiFlush();
            std::ptr::copy_nonoverlapping(bits.cast::<u8>(), pixels.as_mut_ptr(), pixels.len());
            SelectObject(dc, prior);
        }
        if !image.is_null() {
            DeleteObject(image);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        DestroyIcon(icon);
    }
    if pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return None;
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = pixel[3];
        if (1..255).contains(&alpha) {
            for c in &mut pixel[..3] {
                *c = ((*c as u32 * 255) / alpha as u32).min(255) as u8;
            }
        }
    }
    let mut encoded = Vec::new();
    let mut encoder = png::Encoder::new(&mut encoded, 32, 32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .ok()?
        .write_image_data(&pixels)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(encoded)
    ))
}
