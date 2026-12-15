use anyhow::Context;
use miniq_daemon::state::AppState;
use miniq_daemon::{data_dir, generate_token, server, write_connection_info, ConnectionInfo};
use miniq_memory::Store;

fn main() -> anyhow::Result<()> {
    if print_command_info(std::env::args().skip(1).collect())? {
        return Ok(());
    }
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    let instance = miniq_local::DaemonLock::acquire(&dir).with_context(|| {
        format!(
            "cannot acquire miniQ daemon instance lock in {}",
            dir.display()
        )
    })?;
    #[cfg(target_os = "macos")]
    suppress_dock_icon();

    run_with_instance_lock(instance, run(dir))
}

/// Keep AppKit's registration of the bundled daemon out of the Dock when
/// desktop automation constructs window-bound events.
#[cfg(target_os = "macos")]
fn suppress_dock_icon() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let main_thread =
        objc2::MainThreadMarker::new().expect("daemon entrypoint runs on the main thread");
    objc2::rc::autoreleasepool(|_| {
        if !NSApplication::sharedApplication(main_thread)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory)
        {
            eprintln!("miniq-daemon: could not hide the Dock icon");
        }
    });
}

fn run_with_instance_lock(
    instance: miniq_local::DaemonLock,
    daemon: impl std::future::Future<Output = anyhow::Result<()>>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(daemon);
    // Runtime shutdown drains blocking checkpoint writes. Keep the instance
    // locked until they finish so a replacement daemon cannot overtake them.
    drop(runtime);
    drop(instance);
    result
}

async fn run(dir: std::path::PathBuf) -> anyhow::Result<()> {
    // Logs go to stdout (visible in dev terminals) and to a daily-rotated
    // file so installed builds, which run without a console, stay debuggable.
    let file_appender = tracing_appender::rolling::daily(dir.join("logs"), "daemon.log");
    let (file_writer, _log_guard) = tracing_appender::non_blocking(file_appender);
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(file_writer),
        )
        .init();
    let store = Store::open(&dir.join("miniq.db"))?;
    let recovered = store.recover_interrupted_work()?;
    if recovered != miniq_memory::StartupRecovery::default() {
        tracing::warn!(
            sessions = recovered.sessions_failed,
            tool_calls = recovered.tool_calls_cancelled,
            approvals = recovered.approvals_rejected,
            "recovered interrupted work from the previous daemon process"
        );
    }
    // Side conversations are ephemeral: a daemon restart starts without them.
    let side_sessions = store.purge_side_sessions()?;
    if side_sessions > 0 {
        tracing::info!(
            side_sessions,
            "discarded side conversations from the previous process"
        );
    }

    let token = std::env::var("MINIQ_TOKEN").unwrap_or_else(|_| generate_token());
    let port: u16 = std::env::var("MINIQ_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);

    let listener = server::bind(port).await?;
    let addr = listener.local_addr()?;
    write_connection_info(&dir, &ConnectionInfo::current(addr.port(), token.clone())?)?;
    tracing::info!("miniq-daemon listening on ws://{addr}/ws");

    let settings_path = dir.join("settings.json");
    let (settings, settings_failure) = miniq_daemon::load_settings_checked(&settings_path);
    let state = AppState::with_settings(store, token, settings, settings_path);
    if let Some(failure) = settings_failure {
        state.report_settings_load_error(failure);
    }
    if let Err(error) = state.plugins.sync_bundled() {
        tracing::error!(%error, "failed to install bundled plugins");
    }
    if let Err(error) = state.plugins.scan_and_load().await {
        tracing::error!(%error, "failed to scan plugin directory");
    }
    state
        .skills
        .set_plugin_skill_dirs(state.plugins.enabled_skill_directories());
    miniq_daemon::schedule::spawn_scheduler(state.clone());
    miniq_daemon::remote::spawn(state.clone());
    let media_worker = miniq_daemon::media_capabilities::spawn(state.clone());
    let memory_worker = miniq_daemon::memory::spawn(state.clone());
    let ffmpeg_bin_dir = miniq_local::managed_bin_dir(&dir);
    let ffmpeg_shutdown = state.shutdown.clone();
    let ffmpeg_worker = tokio::spawn(async move {
        if miniq_tools::resolve_installed_ffmpeg(&ffmpeg_bin_dir).is_some() {
            return;
        }
        match miniq_tools::ensure_managed_ffmpeg_in(&ffmpeg_bin_dir, &ffmpeg_shutdown).await {
            Ok(paths) => {
                tracing::info!(
                    ffmpeg = %paths.ffmpeg.display(),
                    ffprobe = %paths.ffprobe.display(),
                    "provisioned managed FFmpeg binaries"
                );
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "background FFmpeg provisioning did not complete; view_video will retry on demand"
                );
            }
        }
    });
    let shutdown = state.shutdown.clone();
    let result = server::serve(listener, state).await;
    shutdown.cancel();
    let _ = media_worker.await;
    let _ = memory_worker.await;
    let _ = ffmpeg_worker.await;
    let _ = std::fs::remove_file(dir.join("daemon.json"));
    result
}

fn print_command_info(args: Vec<String>) -> anyhow::Result<bool> {
    match args.as_slice() {
        [] => Ok(false),
        [flag] if flag == "--version" || flag == "-V" => {
            println!("miniq-daemon {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("miniQ shared local daemon\n\nUsage: miniq-daemon [--version | --help]\nUse `miniq` for interactive tasks and `miniq doctor` for diagnostics.\nMINIQ_DATA_DIR and MINIQ_PORT configure the local service.");
            Ok(true)
        }
        _ => anyhow::bail!("unknown daemon argument; use `miniq-daemon --help`"),
    }
}

#[cfg(test)]
mod tests {
    use super::run_with_instance_lock;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn instance_lock_covers_runtime_blocking_write_drain() {
        let directory = tempfile::tempdir().unwrap();
        let instance = miniq_local::DaemonLock::acquire(directory.path()).unwrap();
        let (started, blocking_started) = mpsc::channel();
        let (returning, daemon_returning) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let daemon = std::thread::spawn(move || {
            run_with_instance_lock(instance, async move {
                tokio::task::spawn_blocking(move || {
                    started.send(()).unwrap();
                    let _ = wait.recv_timeout(Duration::from_secs(5));
                });
                returning.send(()).unwrap();
                Ok(())
            })
        });
        blocking_started
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        daemon_returning
            .recv_timeout(Duration::from_secs(3))
            .unwrap();

        let deadline = Instant::now() + Duration::from_millis(100);
        while Instant::now() < deadline {
            let error = miniq_local::DaemonLock::acquire(directory.path())
                .err()
                .expect("replacement daemon must wait for old blocking writes");
            assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
            assert!(!daemon.is_finished());
            std::thread::sleep(Duration::from_millis(2));
        }

        release.send(()).unwrap();
        daemon.join().unwrap().unwrap();
        assert!(miniq_local::DaemonLock::acquire(directory.path()).is_ok());
    }
}
