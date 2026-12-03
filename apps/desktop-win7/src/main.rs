#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use miniq_desktop_win7::{daemon, data_directory, PRODUCT_ID, PRODUCT_NAME};

#[tokio::main]
async fn main() -> Result<(), String> {
    let command = std::env::args().nth(1).unwrap_or_else(|| "start".into());
    match command.as_str() {
        #[cfg(windows)]
        "--prepare-install" => {
            // No host, configuration, environment overrides or daemon startup in this mode.
            let code =
                miniq_desktop_win7::install::entry(std::env::args_os().skip(2).collect()).await;
            std::process::exit(code);
        }
        "--check-runtime" => {
            let path = daemon::check_daemon_binary().map_err(|error| error.to_string())?;
            println!("{PRODUCT_NAME} runtime OK");
            println!("product: {PRODUCT_ID}");
            println!("daemon: {}", path.display());
            println!("data: {}", data_directory().display());
        }
        "--stop" => {
            daemon::DaemonHost::default().shutdown().await?;
            println!("{PRODUCT_NAME} daemon stopped");
        }
        "start" | "--start" => {
            let host = daemon::DaemonHost::default();
            let result = run(&host).await;
            // The installer owns path-verified daemon cleanup. Do not follow a
            // data/daemon override into another installation during an update.
            #[cfg(windows)]
            let installer_exit = miniq_desktop_win7::install::exit_requested();
            #[cfg(windows)]
            let shutdown = if installer_exit {
                miniq_desktop_win7::install::shutdown_after_ui().await
            } else {
                host.shutdown().await
            };
            #[cfg(not(windows))]
            let shutdown = host.shutdown().await;
            finish_shutdown(result, shutdown)?;
        }
        "--help" | "-h" => print_help(),
        other => {
            print_help();
            return Err(format!("未知参数: {other}"));
        }
    }
    Ok(())
}

fn finish_shutdown(result: Result<(), String>, shutdown: Result<(), String>) -> Result<(), String> {
    match (result, shutdown) {
        (Err(error), Err(shutdown)) => Err(format!("{error}; daemon shutdown 失败: {shutdown}")),
        (Err(error), Ok(())) => Err(error),
        (Ok(()), shutdown) => shutdown,
    }
}

async fn run(host: &daemon::DaemonHost) -> Result<(), String> {
    let endpoint = host.ensure().await?;
    println!(
        "{PRODUCT_NAME} daemon started on local port {}",
        endpoint.port
    );
    println!("data: {}", data_directory().display());
    #[cfg(windows)]
    {
        let client = miniq_desktop_win7::rpc::RpcClient::connect(&endpoint).await?;
        let model = miniq_desktop_win7::chat::ChatViewModel::default();
        let runtime = tokio::runtime::Handle::current();
        let mut window = tokio::task::spawn_blocking(move || {
            miniq_desktop_win7::ui::run_native_chat_window("miniQ Legacy", client, model, runtime)
        });
        // A running spawn_blocking task cannot be aborted. The native tray
        // exit owns Windows shutdown; even after Ctrl+C, join the UI loop.
        tokio::select! {
            result = &mut window => result.map_err(|error| error.to_string())??,
            signal = tokio::signal::ctrl_c() => {
                eprintln!("请从 miniQ Legacy 托盘菜单退出，以安全关闭原生窗口。");
                let result = window.await.map_err(|error| error.to_string()).and_then(|result| result);
                match (result, signal) {
                    (Err(error), Err(signal)) => return Err(format!("{error}; 无法等待退出信号: {signal}")),
                    (Err(error), Ok(())) => return Err(error),
                    (Ok(()), Err(signal)) => return Err(format!("无法等待退出信号: {signal}")),
                    (Ok(()), Ok(())) => {}
                }
            }
        }
    }
    #[cfg(not(windows))]
    tokio::signal::ctrl_c()
        .await
        .map_err(|error| format!("无法等待退出信号: {error}"))?;
    Ok(())
}

fn print_help() {
    println!("miniQ Legacy for Windows 7");
    println!();
    println!("Usage: miniq-desktop-win7.exe [start|--check-runtime|--stop|--help]");
    println!("  start              启动本地 miniQ daemon 并等待退出");
    println!("  --check-runtime    检查 Win7 宿主和 daemon 是否已安装");
    println!("  --stop             停止当前 Win7 数据目录对应的 daemon");
    println!("Environment: MINIQ_WIN7_DAEMON_PATH, MINIQ_WIN7_DATA_DIR");
}

#[cfg(test)]
mod tests {
    use super::finish_shutdown;

    #[test]
    fn shutdown_preserves_both_failures() {
        let error =
            finish_shutdown(Err("connect failed".into()), Err("stop failed".into())).unwrap_err();
        assert!(error.contains("connect failed"));
        assert!(error.contains("stop failed"));
    }

    #[test]
    fn shutdown_failure_is_not_hidden() {
        assert_eq!(
            finish_shutdown(Ok(()), Err("stop failed".into())),
            Err("stop failed".into())
        );
        assert_eq!(
            finish_shutdown(Err("UI failed".into()), Ok(())),
            Err("UI failed".into())
        );
        assert_eq!(finish_shutdown(Ok(()), Ok(())), Ok(()));
    }
}
