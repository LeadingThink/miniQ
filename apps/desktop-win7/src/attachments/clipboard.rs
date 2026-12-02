//! Snapshot system-owned HGLOBAL bytes while open; never free or DragFinish them.
use super::lifecycle::{CopyState, CopyTicket, OwnedFile, Prepared};
use super::{formats, image, validate_files};
use std::{path::PathBuf, ptr::copy_nonoverlapping};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*},
};

const CF_HDROP: u32 = 15;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

pub enum Snapshot {
    Files(Vec<u8>),
    Images(Vec<(Vec<u8>, bool)>),
}
pub const BYTE_BUDGET: usize = 256 * 1024 * 1024;
pub fn check_budget(size: usize, remaining: usize) -> Result<(), String> {
    if size == 0 || size > remaining {
        Err("剪贴板附件超过 256 MiB 总字节预算或为空；未截断，请改用添加文件".into())
    } else {
        Ok(())
    }
}
pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}
struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

pub fn png_format() -> Result<u32, String> {
    let name: Vec<u16> = "PNG\0".encode_utf16().collect();
    let format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    if format == 0 {
        Err("注册 PNG 剪贴板格式失败".into())
    } else {
        Ok(format)
    }
}

unsafe fn bytes(format: u32, remaining: usize) -> Result<Vec<u8>, String> {
    let handle = GetClipboardData(format);
    if handle.is_null() {
        return Err("无法读取剪贴板数据".into());
    }
    let size = GlobalSize(handle);
    check_budget(size, remaining)?;
    let pointer = GlobalLock(handle);
    if pointer.is_null() {
        return Err("无法锁定剪贴板数据".into());
    }
    let mut result = Vec::new();
    let allocated = result.try_reserve_exact(size);
    if allocated.is_ok() {
        result.extend_from_slice(std::slice::from_raw_parts(pointer.cast::<u8>(), size));
    }
    GlobalUnlock(handle);
    allocated.map_err(|_| "剪贴板数据内存不足")?;
    Ok(result)
}

/// None delegates text to EDIT's original WM_PASTE handler. Files always win.
pub fn capture(owner: HWND) -> Result<Option<Snapshot>, String> {
    let png = png_format()?;
    unsafe {
        if OpenClipboard(owner) == 0 {
            return Err("剪贴板正被占用，请重试".into());
        }
        let _open = Open;
        if IsClipboardFormatAvailable(CF_HDROP) != 0 {
            return bytes(CF_HDROP, BYTE_BUDGET).map(|v| Some(Snapshot::Files(v)));
        }
        let mut candidates = vec![];
        let mut remaining = BYTE_BUDGET;
        for (format, dib) in [(png, false), (CF_DIBV5, true), (CF_DIB, true)] {
            if IsClipboardFormatAvailable(format) != 0 {
                let data = bytes(format, remaining)?;
                remaining -= data.len();
                candidates.push((data, dib));
            }
        }
        if !candidates.is_empty() {
            return Ok(Some(Snapshot::Images(candidates)));
        }
    }
    Ok(None)
}

impl Snapshot {
    pub fn prepare(self) -> Result<Prepared, String> {
        match self {
            Self::Files(bytes) => validate_files(
                formats::hdrop_wide(&bytes)?
                    .into_iter()
                    .map(PathBuf::from)
                    .collect(),
            )
            .map(Prepared::from),
            Self::Images(candidates) => {
                let file = negotiate(candidates)?;
                let mut attachments = validate_files(vec![file.path.clone()])?;
                attachments[0].mime_type = Some("image/png".into());
                Ok(Prepared {
                    attachments,
                    owned: vec![file],
                })
            }
        }
    }
}
fn negotiate(candidates: Vec<(Vec<u8>, bool)>) -> Result<OwnedFile, String> {
    let mut errors = vec![];
    for (bytes, dib) in candidates {
        match image::normalize(&bytes, dib) {
            Ok(path) => return Ok(OwnedFile::new(path)),
            Err(error) => errors.push(error),
        }
    }
    Err(format!(
        "剪贴板图片所有候选格式均无法解码：{}",
        errors.join("；")
    ))
}

/// Worker-preallocated movable memory; transferred to the OS only on success.
pub struct Block {
    format: u32,
    handle: usize,
}
unsafe impl Send for Block {}
impl Drop for Block {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                GlobalFree(self.handle as _);
            }
        }
    }
}
impl Block {
    fn new(format: u32, bytes: &[u8]) -> Result<Self, String> {
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            if handle.is_null() {
                return Err("剪贴板内存不足".into());
            }
            let block = Self {
                format,
                handle: handle as usize,
            };
            let pointer = GlobalLock(handle);
            if pointer.is_null() {
                return Err("无法锁定剪贴板写入内存".into());
            }
            copy_nonoverlapping(bytes.as_ptr(), pointer.cast(), bytes.len());
            GlobalUnlock(handle);
            Ok(block)
        }
    }
}

pub fn prepare_copy(paths: &[String], as_image: bool) -> Result<Vec<Block>, String> {
    if as_image {
        if paths.len() != 1 {
            return Err("请选择一张图片".into());
        }
        let (png, dib) = image::copy_formats(std::path::Path::new(&paths[0]))?;
        Ok(vec![
            Block::new(png_format()?, &png)?,
            Block::new(CF_DIBV5, &dib)?,
        ])
    } else {
        validate_files(paths.iter().map(PathBuf::from).collect())?;
        Ok(vec![Block::new(CF_HDROP, &formats::hdrop_bytes(paths)?)?])
    }
}

/// Explicit user copy only; UI thread publishes without disk access or encoding.
pub fn publish(
    owner: HWND,
    blocks: Vec<Block>,
    state: &CopyState,
    ticket: CopyTicket,
) -> Result<(), String> {
    unsafe {
        if owner.is_null() || OpenClipboard(owner) == 0 {
            return Err("无法打开剪贴板".into());
        }
        let _open = Open;
        // Check while holding the clipboard, immediately before EmptyClipboard.
        if !state.current(ticket, sequence()) {
            return Err("复制已取消：剪贴板已变化或已有更新的复制请求；未覆盖当前内容".into());
        }
        if EmptyClipboard() == 0 {
            return Err("无法更新剪贴板".into());
        }
        for mut block in blocks {
            if SetClipboardData(block.format, block.handle as _).is_null() {
                return Err("写入剪贴板格式失败；可能已写入部分格式".into());
            }
            block.handle = 0;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_clipboard_budget_rejects_without_truncation() {
        assert!(check_budget(BYTE_BUDGET, BYTE_BUDGET).is_ok());
        assert!(check_budget(BYTE_BUDGET + 1, BYTE_BUDGET).is_err());
        assert!(check_budget(usize::MAX, BYTE_BUDGET).is_err());
        assert!(check_budget(2, 1).is_err());
        assert!(check_budget(0, BYTE_BUDGET).is_err());
    }
    #[test]
    fn attachment_format_negotiation_decodes_dib_after_bad_png_and_icc_v5() {
        let mut dib = vec![0; 44];
        dib[..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        let mut v5 = vec![0; 132];
        v5[..40].copy_from_slice(&dib[..40]);
        v5[..4].copy_from_slice(&124u32.to_le_bytes());
        v5[112..116].copy_from_slice(&128u32.to_le_bytes());
        v5[116..120].copy_from_slice(&4u32.to_le_bytes());
        let file = negotiate(vec![(b"bad png".to_vec(), false), (v5, true), (dib, true)]).unwrap();
        assert!(file.path.exists());
        let path = file.path.clone();
        drop(file);
        assert!(!path.exists());
        assert!(negotiate(vec![(b"bad".to_vec(), false)]).is_err());
    }
    #[test]
    #[ignore = "Explicit opt-in only on a disposable desktop: overwrites that desktop's clipboard; arbitrary owner-rendered formats cannot be restored losslessly"]
    fn attachment_real_win32_clipboard_hdrop_roundtrip() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let owner = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!owner.is_null());
            let paths = vec!["C:/中文.txt".into(), format!("C:/{}.png", "长".repeat(400))];
            let mut state = CopyState::default();
            let ticket = state.begin(sequence());
            publish(
                owner,
                vec![Block::new(CF_HDROP, &formats::hdrop_bytes(&paths).unwrap()).unwrap()],
                &state,
                ticket,
            )
            .unwrap();
            match capture(owner).unwrap().unwrap() {
                Snapshot::Files(bytes) => assert_eq!(formats::hdrop_wide(&bytes).unwrap(), paths),
                _ => panic!("expected files"),
            }
            DestroyWindow(owner);
        }
    }
}
