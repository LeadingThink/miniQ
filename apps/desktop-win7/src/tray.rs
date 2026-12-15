#[cfg(windows)]
mod native {
	use std::ptr::{null, null_mut};
	use windows_sys::Win32::{
		Foundation::{HWND, LPARAM, POINT, WPARAM},
		UI::{Shell::{ShellExecuteW, Shell_NotifyIconW, NOTIFYICONDATAW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK}, WindowsAndMessaging::*},
	};
	const CALLBACK: u32 = WM_APP + 20;
	fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }
	fn data(hwnd: HWND) -> NOTIFYICONDATAW {
		let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
		data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
		data.hWnd = hwnd; data.uID = 1;
		data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP; data.uCallbackMessage = CALLBACK;
		data.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
		let tip = wide("miniQ Legacy — 双击显示聊天窗口");
		data.szTip[..tip.len()].copy_from_slice(&tip);
		data
	}
	pub fn install(hwnd: HWND) -> Result<(), String> {
		if unsafe { Shell_NotifyIconW(NIM_ADD, &data(hwnd)) } == 0 { return Err("创建系统托盘图标失败".into()); }
		Ok(())
	}
	pub fn remove(hwnd: HWND) { unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd)); } }
	pub fn notify_approval(hwnd: HWND) {
		let mut notification = data(hwnd);
		notification.uFlags = NIF_INFO;
		notification.dwInfoFlags = NIIF_INFO;
		let title = wide("miniQ · 有会话等待审批");
		let body = wide("打开 miniQ，在会话列表中选择标有「待审批」的会话，查看并处理请求。");
		notification.szInfoTitle[..title.len()].copy_from_slice(&title);
		notification.szInfo[..body.len()].copy_from_slice(&body);
		unsafe { Shell_NotifyIconW(NIM_MODIFY, &notification); }
	}
	pub fn open_target(hwnd: HWND, path: &std::path::Path) -> Result<(), String> {
		use std::os::windows::ffi::OsStrExt;
		let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
		let result = unsafe { ShellExecuteW(hwnd, wide("open").as_ptr(), path.as_ptr(), null(), null(), SW_SHOWNORMAL) };
		if result as isize <= 32 { Err("系统没有可用的文件查看器或目录无法打开".into()) } else { Ok(()) }
	}
	pub fn handle_message(hwnd: HWND, message: u32, _: WPARAM, lparam: LPARAM) -> bool {
		unsafe {
			let restarted = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
			if restarted != 0 && message == restarted { if install(hwnd).is_err() { ShowWindow(hwnd, SW_SHOW); } return true; }
			if message != CALLBACK { return false; }
			match lparam as u32 {
				WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => { ShowWindow(hwnd, SW_RESTORE); SetForegroundWindow(hwnd); }
				WM_RBUTTONUP | WM_CONTEXTMENU => {
					let menu = CreatePopupMenu(); if menu.is_null() { return true; }
					AppendMenuW(menu, MF_STRING, 1, wide("显示 miniQ").as_ptr());
					AppendMenuW(menu, MF_STRING, 2, wide("打开数据目录").as_ptr());
					AppendMenuW(menu, MF_SEPARATOR, 0, null());
					AppendMenuW(menu, MF_STRING, 3, wide("退出 miniQ").as_ptr());
					let mut position: POINT = std::mem::zeroed(); GetCursorPos(&mut position);
					SetForegroundWindow(hwnd);
					let selected = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, position.x, position.y, 0, hwnd, null());
					DestroyMenu(menu); PostMessageW(hwnd, WM_NULL, 0, 0);
					match selected {
						1 => { ShowWindow(hwnd, SW_RESTORE); SetForegroundWindow(hwnd); }
						2 => {
							let directory = crate::data_directory();
							let result = std::fs::create_dir_all(&directory).map_err(|error| error.to_string()).and_then(|_| open_target(hwnd, &directory));
							if let Err(error) = result { MessageBoxW(hwnd, wide(&error).as_ptr(), wide("miniQ").as_ptr(), MB_OK | MB_ICONERROR); }
						}
						3 => { DestroyWindow(hwnd); }
						_ => {}
					}
				}
				_ => {}
			}
			true
		}
	}
}
#[cfg(windows)]
pub use native::{handle_message, install, notify_approval, open_target, remove};