use std::{
    io,
    mem::{size_of, zeroed},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::CompareStringOrdinal,
    NetworkManagement::IpHelper::*,
    System::{Diagnostics::ToolHelp::*, Threading::*},
    UI::WindowsAndMessaging::*,
};

pub(super) const NAMES: [&str; 2] = ["miniq-desktop-win7.exe", "miniq-daemon.exe"];
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
pub(super) struct Process {
    handle: Handle,
    pub pid: u32,
    pub gui: bool,
    path: PathBuf,
}
fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().collect()
}
fn same_path(left: &Path, right: &Path) -> bool {
    let (a, b) = (wide(left), wide(right));
    unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) == 2 }
}
fn image(handle: HANDLE) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) } == 0 {
        return Err(io::Error::last_os_error());
    }
    use std::os::windows::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length as usize],
    )))
}
fn canonical_image(handle: HANDLE) -> io::Result<PathBuf> {
    image(handle)?.canonicalize()
}

pub(super) fn installed_processes(directory: &Path) -> io::Result<Vec<Process>> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let snapshot = Handle(snapshot);
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut success = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    let mut result = Vec::new();
    while success != 0 {
        let length = entry
            .szExeFile
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
        if let Some(index) = NAMES.iter().position(|n| n.eq_ignore_ascii_case(&name)) {
            if let Some(process) = Process::open(
                entry.th32ProcessID,
                &directory.join(NAMES[index]),
                index == 0,
            )? {
                result.push(process);
            }
        }
        success = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
        return Err(error);
    }
    Ok(result)
}

impl Process {
    pub(super) fn open(pid: u32, expected: &Path, gui: bool) -> io::Result<Option<Self>> {
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            let error = io::Error::last_os_error();
            // Only invalid PID is disappearance. Access denied is an installation failure.
            return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let handle = Handle(raw);
        if unsafe { WaitForSingleObject(raw, 0) } == WAIT_OBJECT_0 {
            return Ok(None);
        }
        let path = canonical_image(raw)?;
        let expected = match expected.canonicalize() {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !same_path(&path, &expected) {
            return Ok(None);
        }
        Ok(Some(Self {
            handle,
            pid,
            gui,
            path,
        }))
    }
    pub fn running(&self) -> io::Result<bool> {
        match unsafe { WaitForSingleObject(self.handle.0, 0) } {
            WAIT_OBJECT_0 => Ok(false),
            WAIT_TIMEOUT => Ok(true),
            _ => Err(io::Error::last_os_error()),
        }
    }
    fn verify(&self, handle: HANDLE) -> io::Result<()> {
        if !self.running()? || !same_path(&canonical_image(handle)?, &self.path) {
            return Err(io::Error::other("进程已退出或映像身份变化"));
        }
        unsafe fn creation(handle: HANDLE) -> io::Result<u64> {
            let (mut created, mut exit, mut kernel, mut user) =
                (zeroed(), zeroed(), zeroed(), zeroed());
            if GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
        }
        if unsafe { creation(handle)? != creation(self.handle.0)? } {
            return Err(io::Error::other("PID 身份已变化"));
        }
        Ok(())
    }
    pub fn request_exit(&self) -> io::Result<()> {
        if !self.running()? {
            return Ok(());
        }
        self.verify(self.handle.0)?;
        // Enumerate hidden top-level windows too. Never send WM_CLOSE to a daemon.
        struct SendState<'a> {
            process: &'a Process,
            error: Option<io::Error>,
        }
        unsafe extern "system" fn send(hwnd: HWND, data: isize) -> i32 {
            let state = &mut *(data as *mut SendState<'_>);
            let process = state.process;
            let mut pid = 0;
            let thread = GetWindowThreadProcessId(hwnd, &mut pid);
            let mut class = [0u16; 64];
            let count = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if pid == process.pid
                && String::from_utf16_lossy(&class[..count.max(0) as usize]) == "miniQLegacyWindow"
            {
                match process.running() {
                    Ok(false) => return 1,
                    Err(error) => {
                        state.error = Some(error);
                        return 0;
                    }
                    Ok(true) => {}
                }
                if PostMessageW(hwnd, super::EXIT_MESSAGE, 0, 0) == 0 {
                    state.error = Some(io::Error::last_os_error());
                    return 0;
                }
                // 0.1.257 ignores EXIT_MESSAGE and WM_CLOSE only hides the window.
                // End that verified UI thread's message loop without relying on its window proc.
                if thread == 0 || PostThreadMessageW(thread, WM_QUIT, 0, 0) == 0 {
                    state.error = Some(io::Error::last_os_error());
                    return 0;
                }
            }
            1
        }
        let mut state = SendState {
            process: self,
            error: None,
        };
        if unsafe { EnumWindows(Some(send), &mut state as *mut SendState<'_> as isize) } == 0 {
            return Err(state.error.unwrap_or_else(io::Error::last_os_error));
        }
        Ok(())
    }
    pub fn force(&self) -> io::Result<()> {
        if !self.running()? {
            return Ok(());
        }
        let raw = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                self.pid,
            )
        };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let target = Handle(raw);
        self.verify(target.0)?;
        if unsafe { TerminateProcess(target.0, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    pub fn verify_port(&self, port: u16) -> io::Result<()> {
        let mut length = 0;
        let status = unsafe {
            GetExtendedTcpTable(
                null_mut(),
                &mut length,
                0,
                2,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut buffer = vec![0u32; (length as usize).div_ceil(4)];
        let status = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast(),
                &mut length,
                0,
                2,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let table = buffer.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        let rows = unsafe {
            std::slice::from_raw_parts((*table).table.as_ptr(), (*table).dwNumEntries as usize)
        };
        if !rows
            .iter()
            .any(|row| row.dwOwningPid == self.pid && u16::from_be(row.dwLocalPort as u16) == port)
        {
            return Err(io::Error::other("RPC 监听端口不属于已核验 daemon"));
        }
        self.verify(self.handle.0)
    }
}

pub(super) fn exclusive_files(directory: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    for name in NAMES.into_iter().chain(["README.md"]) {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(directory.join(name))
        {
            Ok(file) => files.push(file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_path_comparison_is_exact_not_prefix_or_basename() {
        assert!(same_path(
            Path::new(r"C:\Legacy\A.exe"),
            Path::new(r"c:\legacy\a.EXE")
        ));
        assert!(!same_path(
            Path::new(r"C:\Legacy\A.exe"),
            Path::new(r"C:\Modern\A.exe")
        ));
        assert!(!same_path(
            Path::new(r"C:\Legacy\A.exe"),
            Path::new(r"C:\Legacy2\A.exe")
        ));
    }
}
