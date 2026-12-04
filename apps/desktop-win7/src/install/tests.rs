use super::*;
use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture {
    directory: std::path::PathBuf,
    children: Vec<Child>,
}
impl Fixture {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "miniq-install-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).unwrap();
        Self {
            directory,
            children: Vec::new(),
        }
    }
    fn spawn(&mut self, sub: &str) -> (u32, std::path::PathBuf) {
        self.spawn_mode(sub, "none")
    }
    fn spawn_mode(&mut self, sub: &str, native: &str) -> (u32, std::path::PathBuf) {
        let directory = self.directory.join(sub);
        fs::create_dir_all(&directory).unwrap();
        let executable = directory.join("miniq-desktop-win7.exe");
        fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
        let child = Command::new(&executable)
            .args([
                "--exact",
                "install::tests::install_child_wait",
                "--ignored",
                "--nocapture",
            ])
            .env("MINIQ_INSTALL_TEST_READY", directory.join("ready"))
            .env("MINIQ_INSTALL_TEST_NATIVE", native)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        self.children.push(child);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !directory.join("ready").exists() {
            assert!(std::time::Instant::now() < deadline, "child did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        (pid, executable)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}
#[test]
#[ignore = "only invoked explicitly by a spawned test executable"]
fn install_child_wait() {
    let Some(ready) = std::env::var_os("MINIQ_INSTALL_TEST_READY") else {
        return;
    };
    let native = std::env::var("MINIQ_INSTALL_TEST_NATIVE").unwrap_or_default();
    if native != "none" {
        native_child(ready, native == "current");
        return;
    }
    fs::write(ready, b"ready").unwrap();
    loop {
        std::thread::park_timeout(Duration::from_secs(60));
    }
}
#[test]
fn install_arguments_reject_implicit_force() {
    assert!(arguments(&[]).is_err());
    assert!(arguments(&["C:\\test".into(), "--force".into()]).is_err());
    assert!(!arguments(&["C:\\test".into()]).unwrap().1);
    assert!(
        arguments(&["C:\\test".into(), "--force-confirmed".into()])
            .unwrap()
            .1
    );
}
#[tokio::test]
async fn install_exact_path_timeout_no_force_then_opt_in_force() {
    let mut fixture = Fixture::new();
    let (pid, path) = fixture.spawn("installed");
    let (other_pid, other_path) = fixture.spawn("other");
    assert!(Process::open(pid, &other_path, true).unwrap().is_none());
    let exact = Process::open(pid, &path, true).unwrap().unwrap();
    assert!(exact.running().unwrap());
    // Test only our own retained child handles, not process-wide discovery.
    exact.request_exit().unwrap();
    assert!(
        !finish_processes(&[exact], false, Duration::from_millis(30))
            .await
            .unwrap()
    );
    assert!(fixture.children[0].try_wait().unwrap().is_none());
    let exact = Process::open(pid, &path, true).unwrap().unwrap();
    assert!(finish_processes(&[exact], true, Duration::from_millis(30))
        .await
        .unwrap());
    assert!(Process::open(other_pid, &other_path, true)
        .unwrap()
        .unwrap()
        .running()
        .unwrap());
}

fn native_child(ready: OsString, supports_exit_message: bool) {
    use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
    unsafe extern "system" fn current_procedure(
        hwnd: HWND,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match message {
            EXIT_MESSAGE => {
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, message, wp, lp),
        }
    }
    unsafe extern "system" fn legacy_procedure(
        hwnd: HWND,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match message {
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            _ => DefWindowProcW(hwnd, message, wp, lp),
        }
    }
    unsafe {
        let class: Vec<u16> = "miniQLegacyWindow\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(if supports_exit_message {
                current_procedure
            } else {
                legacy_procedure
            }),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        assert_ne!(RegisterClassW(&wc), 0);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            100,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        assert!(!hwnd.is_null());
        fs::write(ready, b"ready").unwrap();
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[tokio::test]
async fn install_native_child_receives_normal_exit_without_force() {
    let mut fixture = Fixture::new();
    let (pid, path) = fixture.spawn_mode("normal", "current");
    let process = Process::open(pid, &path, true).unwrap().unwrap();
    process.request_exit().unwrap();
    assert!(finish_processes(&[process], false, Duration::from_secs(5))
        .await
        .unwrap());
    assert!(fixture.children[0].wait().unwrap().success());
}

#[tokio::test]
async fn install_legacy_child_exits_when_new_message_is_ignored() {
    let mut fixture = Fixture::new();
    let (pid, path) = fixture.spawn_mode("legacy", "legacy");
    let process = Process::open(pid, &path, true).unwrap().unwrap();
    process.request_exit().unwrap();
    assert!(finish_processes(&[process], false, Duration::from_secs(5))
        .await
        .unwrap());
    assert!(fixture.children[0].wait().unwrap().success());
}
#[test]
fn install_file_lock_fails_closed_and_recovers() {
    let fixture = Fixture::new();
    let path = fixture.directory.join("README.md");
    fs::write(&path, b"test").unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap();
    assert!(exclusive_files(&fixture.directory).is_err());
    drop(lock);
    exclusive_files(&fixture.directory).unwrap();
}
#[test]
fn install_query_failure_is_not_absence() {
    // PID 0 is invalid (absence); the System PID is protected (query failure).
    assert!(Process::open(0, Path::new(r"C:\nonexistent.exe"), false)
        .unwrap()
        .is_none());
    assert!(Process::open(4, Path::new(r"C:\nonexistent.exe"), false).is_err());
}

#[test]
fn install_rpc_port_must_belong_to_verified_process() {
    let path = std::env::current_exe().unwrap();
    let own = Process::open(std::process::id(), &path, false)
        .unwrap()
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    own.verify_port(port).unwrap();
    let mut fixture = Fixture::new();
    let (pid, child_path) = fixture.spawn("port-not-owned");
    let child = Process::open(pid, &child_path, false).unwrap().unwrap();
    assert!(child.verify_port(port).is_err());
    assert!(child.running().unwrap());
}
