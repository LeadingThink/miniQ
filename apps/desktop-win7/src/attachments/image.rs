//! GDI+ v1 only. All disk access and conversion runs off the UI thread.
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::{core::GUID, Win32::Graphics::GdiPlus as gd};

static NEXT: AtomicU64 = AtomicU64::new(0);
const PNG_ENCODER: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);

pub fn unique_path(extension: &str) -> Result<PathBuf, String> {
    let dir = crate::data_directory().join("attachments");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(dir.join(format!(
        "paste-{time}-{}-{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        extension
    )))
}

struct Image {
    pointer: *mut gd::GpImage,
    token: usize,
}
impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            if !self.pointer.is_null() {
                gd::GdipDisposeImage(self.pointer);
            }
            gd::GdiplusShutdown(self.token);
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

impl Image {
    fn load(path: &Path) -> Result<Self, String> {
        let input = gd::GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        let mut token = 0;
        if unsafe { gd::GdiplusStartup(&mut token, &input, null_mut()) } != gd::Ok {
            return Err("启动 GDI+ 失败".into());
        }
        let mut image = Self {
            pointer: null_mut(),
            token,
        };
        if unsafe { gd::GdipLoadImageFromFile(wide(path).as_ptr(), &mut image.pointer) } != gd::Ok
            || image.pointer.is_null()
        {
            return Err("剪贴板图片无法解码".into());
        }
        Ok(image)
    }
    fn png(&self, path: &Path) -> Result<(), String> {
        if unsafe {
            gd::GdipSaveImageToFile(
                self.pointer,
                wide(path).as_ptr(),
                &PNG_ENCODER,
                std::ptr::null(),
            )
        } != gd::Ok
        {
            return Err("PNG 编码失败".into());
        }
        Ok(())
    }
    fn dib(&self) -> Result<Vec<u8>, String> {
        let (mut width, mut height) = (0, 0);
        unsafe {
            if gd::GdipGetImageWidth(self.pointer, &mut width) != gd::Ok
                || gd::GdipGetImageHeight(self.pointer, &mut height) != gd::Ok
                || width == 0
                || height == 0
                || width > i32::MAX as u32
                || height > i32::MAX as u32
                || width as u64 * height as u64 * 4 > (super::clipboard::BYTE_BUDGET - 124) as u64
            {
                return Err("图片尺寸无效".into());
            }
            let rect = gd::Rect {
                X: 0,
                Y: 0,
                Width: width as i32,
                Height: height as i32,
            };
            let mut bits = gd::BitmapData::default();
            let bitmap = self.pointer.cast();
            // 32bpp ARGB (GDI+ v1 PixelFormat32bppARGB).
            if gd::GdipBitmapLockBits(
                bitmap,
                &rect,
                gd::ImageLockModeRead as u32,
                0x26200a,
                &mut bits,
            ) != gd::Ok
            {
                return Err("无法读取图片像素".into());
            }
            let result = dib_from_bits(width, height, &bits);
            gd::GdipBitmapUnlockBits(bitmap, &mut bits);
            result
        }
    }
}

unsafe fn dib_from_bits(width: u32, height: u32, bits: &gd::BitmapData) -> Result<Vec<u8>, String> {
    let row = (width as usize).checked_mul(4).ok_or("图片过大")?;
    let size = row.checked_mul(height as usize).ok_or("图片过大")?;
    if size > super::clipboard::BYTE_BUDGET - 124
        || size > isize::MAX as usize
        || bits.Scan0.is_null()
        || (bits.Stride.unsigned_abs() as usize) < row
    {
        return Err("图片像素布局无效或过大".into());
    }
    let span = (height as usize - 1)
        .checked_mul(bits.Stride.unsigned_abs() as usize)
        .and_then(|offset| offset.checked_add(row))
        .ok_or("图片像素跨度过大")?;
    if span > isize::MAX as usize {
        return Err("图片像素跨度过大".into());
    }
    let length = size.checked_add(124).ok_or("图片过大")?;
    let mut dib = Vec::new();
    dib.try_reserve_exact(length).map_err(|_| "图片内存不足")?;
    dib.resize(length, 0);
    dib[..4].copy_from_slice(&124u32.to_le_bytes());
    dib[4..8].copy_from_slice(&width.to_le_bytes());
    dib[8..12].copy_from_slice(&(-(height as i32)).to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32u16.to_le_bytes());
    dib[16..20].copy_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    dib[20..24].copy_from_slice(&(size as u32).to_le_bytes());
    for (offset, mask) in [
        (40, 0x00ff0000u32),
        (44, 0x0000ff00),
        (48, 0x000000ff),
        (52, 0xff000000),
    ] {
        dib[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
    }
    dib[56..60].copy_from_slice(&0x73524742u32.to_le_bytes()); // LCS_sRGB
    dib[108..112].copy_from_slice(&4u32.to_le_bytes()); // LCS_GM_IMAGES
    for y in 0..height as usize {
        let source = (bits.Scan0 as *const u8).offset(y as isize * bits.Stride as isize);
        dib[124 + y * row..124 + (y + 1) * row]
            .copy_from_slice(std::slice::from_raw_parts(source, row));
    }
    Ok(dib)
}

pub fn normalize(bytes: &[u8], dib: bool) -> Result<PathBuf, String> {
    let source = unique_path(if dib { "bmp" } else { "source" })?;
    let data = if dib {
        super::formats::dib_bmp(bytes)?
    } else {
        bytes.to_vec()
    };
    let source_guard = super::lifecycle::OwnedFile::new(source.clone());
    std::fs::write(&source, data).map_err(|e| e.to_string())?;
    let result = (|| {
        let image = Image::load(&source)?;
        let path = unique_path("png")?;
        let mut output = super::lifecycle::OwnedFile::new(path.clone());
        image.png(&path)?;
        output.keep = true;
        Ok(path)
    })();
    // Drop private staging on success/error. Returned PNG ownership passes to Prepared.
    drop(source_guard);
    result
}

pub fn copy_formats(path: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let image = Image::load(path)?;
    let dib = image.dib()?;
    let staging = unique_path("png")?;
    let _staging = super::lifecycle::OwnedFile::new(staging.clone());
    image.png(&staging)?;
    let result = std::fs::read(&staging)
        .map(|png| (png, dib))
        .map_err(|e| e.to_string());
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_export_v5_preserves_alpha_and_png_transparency() {
        let mut pixels = [17u8, 33, 99, 64];
        let bits = gd::BitmapData {
            Width: 1,
            Height: 1,
            Stride: 4,
            Scan0: pixels.as_mut_ptr().cast(),
            ..Default::default()
        };
        let dib = unsafe { dib_from_bits(1, 1, &bits) }.unwrap();
        assert_eq!(&dib[124..], &pixels);
        assert_eq!(&dib[52..56], &0xff000000u32.to_le_bytes());
        assert_eq!(&dib[16..20], &3u32.to_le_bytes());
        let path = normalize(&dib, true).unwrap();
        let (_png, exported) = copy_formats(&path).unwrap();
        assert_eq!(exported[127], 64);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn attachment_gdiplus_dib_png_roundtrip_and_copy_formats() {
        let mut dib = vec![0u8; 56];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[40..].copy_from_slice(&[
            0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 255,
        ]);
        let path = normalize(&dib, true).unwrap();
        let (png, copied_dib) = copy_formats(&path).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(super::super::formats::dib_offset(&copied_dib).unwrap(), 124);
        let normalized = normalize(&png, false).unwrap();
        assert!(std::fs::metadata(&normalized).unwrap().len() > 0);
        assert!(normalize(b"not an image", false).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(normalized).unwrap();
    }
}
