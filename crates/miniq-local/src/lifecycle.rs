//! Shared desktop/CLI startup and stop, serialized across processes.
use crate::{read_connection_info, ConnectionInfo, DaemonLock, DaemonProcess};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tokio::time::{sleep, Instant};
use tokio_util::sync::CancellationToken;

mod launch;
mod rpc;
pub use rpc::probe;
const POLL: Duration = Duration::from_millis(50);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
pub const START_TIMEOUT: Duration = Duration::from_secs(90);

/// Hold this through an update's stop/install/wait sequence as well as ordinary startup/stop.
pub struct OperationLock {
    _file: File,
    directory: PathBuf,
}

impl OperationLock {
    pub async fn acquire(directory: &Path, timeout: Duration) -> io::Result<Self> {
        let (file, directory) = launch::operation_file(directory)?;
        let existed = directory.exists();
        let deadline = Instant::now() + timeout;
        loop {
            match crate::try_exclusive_lock(&file) {
                Ok(()) => {
                    if existed && !directory.exists() {
                        return Err(io::Error::new(
                            io::ErrorKind::NotFound,
                            "后台数据目录已迁移，请重新连接",
                        ));
                    }
                    std::fs::create_dir_all(&directory)?;
                    return Ok(Self {
                        _file: file,
                        directory,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "另一客户端正在启动、停止或更新后台，请稍后重试",
                ));
            }
            sleep(POLL).await;
        }
    }

    /// Start while retaining an update transaction's lock through activation.
    pub async fn ensure(
        &self,
        command: impl FnOnce() -> io::Result<Command>,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> io::Result<ConnectionInfo> {
        ensure_locked(&self.directory, command, timeout, cancel).await
    }

    pub async fn stop(self, grace: Duration) -> io::Result<()> {
        self.stop_and_retain(grace).await.map(drop)
    }

    /// Retain serialization while moving data or replacing a stopped daemon.
    pub async fn stop_and_retain(self, grace: Duration) -> io::Result<Self> {
        // Keep ownership of the operation lock even if the caller drops its future.
        tokio::spawn(async move {
            let operation = self;
            let Some(info) = read_connection_info(&operation.directory)? else {
                return Ok(operation);
            };
            let Some(process) = DaemonProcess::open(info.pid, &info.process_identity)? else {
                return Ok(operation);
            };
            stop_verified(info, process, grace).await?;
            Ok(operation)
        })
        .await
        .map_err(io::Error::other)?
    }
}

pub async fn ensure(
    directory: &Path,
    command: impl FnOnce() -> io::Result<Command>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> io::Result<ConnectionInfo> {
    let deadline = Instant::now() + timeout;
    let operation = tokio::select! {
        _ = cancel.cancelled() => return Err(cancelled()),
        result = OperationLock::acquire(directory, timeout) => result?,
    };
    operation
        .ensure(
            command,
            deadline.saturating_duration_since(Instant::now()),
            cancel,
        )
        .await
}

async fn ensure_locked(
    directory: &Path,
    command: impl FnOnce() -> io::Result<Command>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> io::Result<ConnectionInfo> {
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    if timeout.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "等待后台生命周期操作超时",
        ));
    }
    let deadline = Instant::now() + timeout;
    let mut launch = None;
    let mut existing = None;
    let record = read_connection_info(directory);
    if let Ok(Some(info)) = &record {
        match DaemonProcess::open(info.pid, &info.process_identity) {
            Ok(process) => existing = process,
            // A Windows process can be healthy and reachable even when its
            // observation handle is denied (for example after an elevated
            // launch or when a stale PID was reused by a protected process).
            // Keep discovery going so wait_ready can authenticate the daemon
            // instead of retrying the same permission error forever.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(error),
        }
    }
    if existing.is_none() {
        match DaemonLock::acquire(directory) {
            Ok(available) => {
                // A malformed/old record is replaceable only when no daemon owns this directory.
                if let Err(error) = record {
                    if error.kind() != io::ErrorKind::InvalidData {
                        return Err(error);
                    }
                    std::fs::remove_file(directory.join("daemon.json"))?;
                }
                drop(available);
                launch = Some(launch::Launch::start(directory, command()?)?);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                // A direct daemon launch may hold the instance lock before publishing its record.
                record?;
            }
            Err(error) => return Err(error),
        }
    }
    let result = tokio::select! {
        _ = cancel.cancelled() => Err(cancelled()),
        result = wait_ready(directory, deadline, &mut launch, existing) => result,
    };
    if cancel.is_cancelled() {
        if let Some(launch) = &mut launch {
            launch.cancel().await?;
        }
        return Err(cancelled());
    }
    result
}

async fn wait_ready(
    directory: &Path,
    deadline: Instant,
    launch: &mut Option<launch::Launch>,
    existing: Option<DaemonProcess>,
) -> io::Result<ConnectionInfo> {
    loop {
        if let Some(launch) = launch.as_mut() {
            launch.check_exit()?;
        }
        if let Some(process) = &existing {
            if !process.is_running()? {
                return Err(io::Error::other("miniQ 后台在就绪前退出，请查看后台日志"));
            }
        }
        if let Some(info) = read_connection_info(directory)? {
            let launched_pid = launch
                .as_ref()
                .and_then(|launch| launch.child.as_ref()?.id());
            if launched_pid.is_none_or(|pid| pid == info.pid) {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match DaemonProcess::open(info.pid, &info.process_identity) {
                    Ok(Some(process)) => match probe(&info, PROBE_TIMEOUT.min(remaining)).await {
                        Ok(()) if process.is_running()? => return Ok(info),
                        Err(error)
                            if matches!(
                                error.kind(),
                                io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidData
                            ) =>
                        {
                            return Err(error)
                        }
                        _ => {}
                    },
                    Ok(None) => {}
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        // Process observation is an optimization for stale-PID
                        // protection. The authenticated health RPC is sufficient
                        // to reuse a live daemon when Windows denies inspection.
                        match probe(&info, PROBE_TIMEOUT.min(remaining)).await {
                            Ok(()) => return Ok(info),
                            Err(error)
                                if matches!(
                                    error.kind(),
                                    io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidData
                                ) =>
                            {
                                return Err(error)
                            }
                            _ => {}
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if Instant::now() >= deadline {
            let logs = launch
                .as_ref()
                .map(|launch| launch.log.clone())
                .unwrap_or_else(|| directory.join("logs"));
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "miniQ 后台仍未就绪，已保留运行中的进程；请查看日志：{}",
                    logs.display()
                ),
            ));
        }
        sleep(POLL).await;
    }
}

/// Explicit app exit authorizes bounded cleanup, but only after identity verification.
pub async fn stop(directory: &Path, grace: Duration) -> io::Result<()> {
    let operation = OperationLock::acquire(directory, START_TIMEOUT).await?;
    operation.stop(grace).await
}

async fn stop_verified(
    info: ConnectionInfo,
    process: DaemonProcess,
    grace: Duration,
) -> io::Result<()> {
    let shutdown = rpc::call(&info, "daemon.shutdown", PROBE_TIMEOUT).await;
    if shutdown.is_err() {
        tracing::warn!(
            pid = info.pid,
            "daemon shutdown RPC failed; waiting before identity-checked cleanup"
        );
    }
    tokio::task::spawn_blocking(move || process.stop(grace))
        .await
        .map_err(io::Error::other)?
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "miniQ 已取消后台启动")
}

#[cfg(test)]
mod tests;
