//! App icons and names for the window's app list, read from each program's exe.

use windows::core::HSTRING;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// Square RGBA pixels, `size` on a side.
pub struct Icon {
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// The exe's own icon at `size` pixels, or None when it has none Blurman can read.
pub fn exe_icon(path: &str, size: u32) -> Option<Icon> {
    let mut icon = HICON::default();
    let found =
        unsafe { SHDefExtractIconW(&HSTRING::from(path), 0, 0, Some(&mut icon), None, size) };
    if found.is_err() || icon.is_invalid() {
        return None;
    }
    let pixels = unsafe { icon_pixels(icon) };
    unsafe {
        let _ = DestroyIcon(icon);
    }
    pixels
}

/// The name the exe gives itself ("Google Chrome" for chrome.exe): its version resource's file
/// description, or its product name. None when it has neither, or only its own file name.
pub fn exe_name(path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    let file = HSTRING::from(path);
    let size = unsafe { GetFileVersionInfoSizeW(&file, None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()) }.ok()?;
    // The languages and code pages the resource has strings in; the first is the one to read.
    let mut pointer = std::ptr::null_mut();
    let mut length = 0u32;
    let languages = unsafe {
        VerQueryValueW(
            data.as_ptr().cast(),
            &HSTRING::from(r"\VarFileInfo\Translation"),
            &mut pointer,
            &mut length,
        )
    };
    let mut tables = Vec::new();
    if languages.as_bool() && length >= 4 {
        let pair = unsafe { std::slice::from_raw_parts(pointer as *const u16, 2) };
        tables.push(format!("{:04x}{:04x}", pair[0], pair[1]));
    }
    // English, Unicode: where most programs put them anyway.
    tables.push("040904b0".to_string());
    tables.push("040904e4".to_string());
    let read = |table: &str, key: &str| -> Option<String> {
        let mut pointer = std::ptr::null_mut();
        let mut length = 0u32;
        let query = HSTRING::from(format!(r"\StringFileInfo\{table}\{key}"));
        let found = unsafe { VerQueryValueW(data.as_ptr().cast(), &query, &mut pointer, &mut length) };
        if !found.as_bool() || length == 0 {
            return None;
        }
        let text = unsafe { std::slice::from_raw_parts(pointer as *const u16, length as usize) };
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches(char::from(0)).trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let stem = std::path::Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    for table in &tables {
        for key in ["FileDescription", "ProductName"] {
            if let Some(name) = read(table, key) {
                // Some programs describe themselves as their file name ("cs2.exe"), which says
                // nothing more; "Discord" for discord.exe still reads better.
                let plain = name.to_lowercase();
                if plain != format!("{stem}.exe") && name.len() <= 48 {
                    return Some(name);
                }
            }
        }
    }
    None
}

unsafe fn icon_pixels(icon: HICON) -> Option<Icon> {
    let mut info = ICONINFO::default();
    GetIconInfo(icon, &mut info).ok()?;
    let dc = CreateCompatibleDC(None);
    let color = read_bitmap(dc, info.hbmColor);
    let mask = read_bitmap(dc, info.hbmMask);
    let _ = DeleteDC(dc);
    let _ = DeleteObject(info.hbmColor.into());
    let _ = DeleteObject(info.hbmMask.into());
    let (width, height, mut bgra) = color?;
    if width != height || width == 0 {
        return None;
    }
    // Old icons carry no alpha and mark transparency in the mask instead: white is clear.
    let (pixels, _) = bgra.as_chunks_mut::<4>();
    if pixels.iter().all(|px| px[3] == 0) {
        let (_, _, mask) = mask?;
        let (mask, _) = mask.as_chunks::<4>();
        for (px, m) in pixels.iter_mut().zip(mask) {
            px[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    for px in pixels {
        px.swap(0, 2);
    }
    Some(Icon {
        size: width,
        rgba: bgra,
    })
}

/// A bitmap as top-down 32-bit BGRA rows.
unsafe fn read_bitmap(dc: HDC, bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    if bitmap.is_invalid() {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    // With no buffer, GetDIBits only fills in the size.
    if GetDIBits(dc, bitmap, 0, 0, None, &mut info, DIB_RGB_COLORS) == 0 {
        return None;
    }
    let width = info.bmiHeader.biWidth.unsigned_abs();
    let height = info.bmiHeader.biHeight.unsigned_abs();
    if width == 0 || height == 0 || width > 512 || height > 512 {
        return None;
    }
    info.bmiHeader.biHeight = -(height as i32);
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;
    info.bmiHeader.biSizeImage = 0;
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let lines = GetDIBits(
        dc,
        bitmap,
        0,
        height,
        Some(pixels.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    (lines == height as i32).then_some((width, height, pixels))
}
