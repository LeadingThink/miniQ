use crate::{connection::LocalDaemonEndpoint, data_directory};
use miniq_local::lifecycle;
use std::{io, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

const STOP_GRACE: Duration = Duration::from_secs(10);

/// Owns the local daemon lifecycle for the isolated Win7 product.
#[derive(Clone, Default)]
pub struct DaemonHost {
    shutdown: CancellationToken,
    operation: Arc<Mutex<()>>,
}

impl DaemonHost {
    pub async fn ensure(&self) -> Result<LocalDaemonEndpoint, String> {
        let _operation = self.operation.lock().await;
        if self.shutdown.is_cancelled() {
            return Err("miniQ Legacy 正在退出，无法启动后台".into());
        }
        let binary = find_daemon_binary().map_err(|error| error.to_string())?;
        let directory = data_directory();
        let cancel = self.shutdown.clone();
        let info =
            lifecycle::ensure(&directory, move || Ok(daemon_command(&binary)), lifecycle::START_TIMEOUT, &cancel)
                .await
                .map_err(|error| error.to_string())?;
        Ok(LocalDaemonEndpoint::from_connection(&info))
    }

    pub async fn shutdown(&self) -> Result<(), String> {
        let _operation = self.operation.lock().await;
        self.shutdown.cancel();
        lifecycle::stop(&data_directory(), STOP_GRACE).await.map_err(|error| error.to_string())
    }
}

pub fn check_daemon_binary() -> io::Result<PathBuf> {
    find_daemon_binary()
}

fn daemon_command(binary: &std::path::Path) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(binary);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW, supported on Windows 7.
    }
    command
}

fn find_daemon_binary() -> io::Result<PathBuf> {
    let candidates = daemon_binary_candidates();
    candidates.iter().find(|candidate| candidate.is_file()).cloned().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("miniq-daemon.exe 未找到；请设置 MINIQ_WIN7_DAEMON_PATH。已检查 {} 个位置", candidates.len()),
        )
    })
}

fn daemon_binary_candidates() -> Vec<PathBuf> {
    let executable = if cfg!(windows) { "miniq-daemon.exe" } else { "miniq-daemon" };
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("MINIQ_WIN7_DAEMON_PATH") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(directory) = current.parent() {
            candidates.push(directory.join(executable));
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_path_override_is_first_candidate() {
        let previous = std::env::var_os("MINIQ_WIN7_DAEMON_PATH");
        std::env::set_var("MINIQ_WIN7_DAEMON_PATH", r"C:\miniQ-win7\miniq-daemon.exe");
        assert_eq!(daemon_binary_candidates().first(), Some(&PathBuf::from(r"C:\miniQ-win7\miniq-daemon.exe")));
        match previous {
            Some(value) => std::env::set_var("MINIQ_WIN7_DAEMON_PATH", value),
            None => std::env::remove_var("MINIQ_WIN7_DAEMON_PATH"),
        }
    }

    #[test]
    fn missing_daemon_error_does_not_expose_a_token() {
        let error = find_daemon_binary().unwrap_err().to_string();
        assert!(!error.contains("token"));
        assert!(error.contains("MINIQ_WIN7_DAEMON_PATH"));
    }
}
