//! Installer-only shutdown. Never use environment daemon/data overrides here.
use std::{ffi::OsString, path::Path, time::Duration};

mod process;
use process::{exclusive_files, installed_processes, Process};
pub const EXIT_MESSAGE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 71;
const GRACE: Duration = Duration::from_secs(12);
pub const NEED_FORCE: i32 = 20;
static EXIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn exit_requested() -> bool {
    EXIT_REQUESTED.load(std::sync::atomic::Ordering::SeqCst)
}
pub fn request_ui_exit() {
    EXIT_REQUESTED.store(true, std::sync::atomic::Ordering::SeqCst);
}
#[cfg(test)]
pub fn reset_test_exit() {
    EXIT_REQUESTED.store(false, std::sync::atomic::Ordering::SeqCst);
}

pub async fn entry(args: Vec<OsString>) -> i32 {
    let result = async {
        if let [directory, flag] = args.as_slice() {
            if flag == "--check-only" {
                let directory = Path::new(directory);
                if !directory.is_absolute() {
                    return Err("安装目录必须为绝对路径".into());
                }
                if directory.exists() {
                    if !installed_processes(directory)
                        .map_err(|e| e.to_string())?
                        .is_empty()
                    {
                        return Err("/NOCLOSEAPPLICATIONS: 请手动退出当前安装目录中的程序".into());
                    }
                    exclusive_files(directory).map_err(|e| e.to_string())?;
                }
                return Ok(true);
            }
        }
        let (directory, force) = arguments(&args)?;
        prepare(directory, force, GRACE).await
    }
    .await;
    match result {
        Ok(true) => 0,
        Ok(false) => NEED_FORCE,
        Err(error) => {
            eprintln!("安装前退出失败: {error}");
            1
        }
    }
}

fn arguments(args: &[OsString]) -> Result<(&Path, bool), String> {
    match args {
        [directory] => Ok((Path::new(directory), false)),
        [directory, flag] if flag == "--force-confirmed" => Ok((Path::new(directory), true)),
        _ => Err("必须指定安装目录；只允许明确确认后的 --force-confirmed".into()),
    }
}

async fn prepare(directory: &Path, force: bool, grace: Duration) -> Result<bool, String> {
    if !directory.is_absolute() {
        return Err("安装目录必须为绝对路径".into());
    }
    // A fresh install has no processes/files to close. Still check existing files below.
    if !directory.exists() {
        return Ok(true);
    }
    let directory = directory.canonicalize().map_err(|e| e.to_string())?;
    let processes = installed_processes(&directory).map_err(|e| e.to_string())?;
    for process in &processes {
        if process.gui {
            process.request_exit().map_err(|e| e.to_string())?;
        }
    }
    // GUI owns its daemon lifecycle; allow it to finish before handling an orphan.
    wait(&processes, true, grace).await?;
    for process in &processes {
        if !process.gui && process.running().map_err(|e| e.to_string())? {
            // Only the fixed legacy record is consulted. A data override cannot redirect us.
            // Missing/overridden/stale records are NOT permission to force a process.
            if let Err(error) = shutdown_daemon(process).await {
                eprintln!("已核验 daemon 无法正常退出（未强退）: {error}");
            }
        }
    }
    if !finish_processes(&processes, force, grace).await? {
        return Ok(false);
    }
    // Catch respawns without ever expanding force authorization to new PIDs.
    if !installed_processes(&directory)
        .map_err(|e| e.to_string())?
        .is_empty()
    {
        return Err("安装目录内出现新进程，请退出后重试".into());
    }
    exclusive_files(&directory)
        .map_err(|e| format!("文件仍被占用或不可写，请手动关闭占用者: {e}"))?;
    Ok(true)
}

async fn finish_processes(
    processes: &[Process],
    force: bool,
    grace: Duration,
) -> Result<bool, String> {
    if !wait(processes, false, grace).await? {
        if !force {
            return Ok(false);
        }
        for process in processes {
            process.force().map_err(|e| e.to_string())?;
        }
        if !wait(processes, false, Duration::from_secs(5)).await? {
            return Err("确认强退后进程仍未退出".into());
        }
    }
    Ok(true)
}

async fn wait(processes: &[Process], gui_only: bool, timeout: Duration) -> Result<bool, String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let mut running = false;
        for process in processes.iter().filter(|p| !gui_only || p.gui) {
            running |= process.running().map_err(|e| e.to_string())?;
        }
        if !running {
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn shutdown_daemon(process: &Process) -> Result<(), String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA 未定义")?;
    let info = miniq_local::read_connection_info(&Path::new(&base).join("miniq-win7"))
        .map_err(|e| e.to_string())?
        .ok_or("缺少 Win7 daemon 连接记录")?;
    if info.pid != process.pid || !process.running().map_err(|e| e.to_string())? {
        return Err("daemon 记录 PID 不匹配".into());
    }
    let identity = miniq_local::DaemonProcess::open(info.pid, &info.process_identity)
        .map_err(|e| e.to_string())?
        .ok_or("daemon 记录身份不匹配")?;
    process.verify_port(info.port).map_err(|e| e.to_string())?;
    let result = tokio::time::timeout(Duration::from_secs(2), async {
        let client = crate::rpc::RpcClient::connect(
            &crate::connection::LocalDaemonEndpoint::from_connection(&info),
        )
        .await?;
        client
            .call::<serde_json::Value>("daemon.shutdown", serde_json::json!({}))
            .await
    })
    .await
    .map_err(|_| "daemon 正常退出 RPC 超时".to_string())?;
    drop(identity);
    result.map(|_| ())
}

/// UI has returned; gracefully stop only this executable directory's daemon.
/// Never force here: only the installer can obtain that user authorization.
pub async fn shutdown_after_ui() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let directory = exe.parent().ok_or("缺少可执行文件目录")?;
    for process in installed_processes(directory).map_err(|e| e.to_string())? {
        if !process.gui {
            shutdown_daemon(&process).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "install/tests.rs"]
mod tests;
