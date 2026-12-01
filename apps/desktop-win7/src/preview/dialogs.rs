use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null};
use windows_sys::Win32::{
    Foundation::HWND,
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
    UI::{Controls::Dialogs::*, Shell::{
        Common::ITEMIDLIST, ILFree, SHBrowseForFolderW, SHGetPathFromIDListEx,
        BROWSEINFOW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, GPFIDL_DEFAULT,
    }},
};

struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, String> {
        let result = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        if result < 0 {
            return Err(format!("目录选择器需要 UI 线程的 STA COM 环境：HRESULT 0x{:08X}", result as u32));
        }
        // Both S_OK and S_FALSE increment this thread's COM initialization count.
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize(); } }
}

struct ItemIdList(*mut ITEMIDLIST);

impl Drop for ItemIdList {
    fn drop(&mut self) { unsafe { ILFree(self.0); } }
}

fn path_from_buffer(buffer: &[u16]) -> Result<PathBuf, String> {
    let end = buffer.iter().position(|value| *value == 0).ok_or("系统返回的路径未终止")?;
    if end == 0 { return Err("系统返回了空路径".into()); }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..end])))
}

pub fn choose_directory(owner: HWND) -> Result<Option<PathBuf>, String> {
    let _apartment = Apartment::enter()?;
    let title = super::wide("选择项目目录");
    let mut display = [0u16; 260];
    let info = BROWSEINFOW {
        hwndOwner: owner, pszDisplayName: display.as_mut_ptr(), lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE, ..Default::default()
    };
    let pointer = unsafe { SHBrowseForFolderW(&info) };
    if pointer.is_null() { return Ok(None); }
    let selection = ItemIdList(pointer);
    let mut path = vec![0u16; 32768];
    if unsafe { SHGetPathFromIDListEx(selection.0, path.as_mut_ptr(), path.len() as u32, GPFIDL_DEFAULT) } == 0 {
        return Err("所选目录不是可访问的文件系统路径，或路径过长".into());
    }
    Ok(Some(path_from_buffer(&path)?))
}

pub(super) fn choose_file(owner: HWND) -> Result<Option<PathBuf>, String> {
    let mut path = vec![0u16; 32768];
    let filter = super::wide(concat!(
        "支持的文件\0*.txt;*.md;*.json;*.toml;*.yaml;*.yml;*.rs;*.ts;*.tsx;*.js;*.css;*.html;*.htm;*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.pdf\0",
        "所有文件\0*.*\0"
    ));
    let title = super::wide("预览文件（HTML 仅显示源码；PDF 使用系统查看器）");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner, lpstrFilter: filter.as_ptr(), nFilterIndex: 1,
        lpstrFile: path.as_mut_ptr(), nMaxFile: path.len() as u32, lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 { Ok(None) } else { Err(format!("打开文件对话框失败：0x{error:08X}")) };
    }
    Ok(Some(path_from_buffer(&path)?))
}