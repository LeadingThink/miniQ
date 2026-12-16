//! miniQ desktop shell: window management plus daemon discovery/launch.
//! All agent logic lives in the separate `miniq-daemon` process; the UI talks
//! to it over WebSocket. The shell only hands the connection info to the UI.

mod account_transport;
mod app_menu;
mod apple_speech;
mod browser;
mod child_overlay;
mod companion;
mod context_usage_overlay;
mod daemon;
mod data_directory;
mod dragged_image;
mod export_file;
mod file_link_actions;
mod file_link_apps;
mod html_preview;
#[cfg(all(test, windows))]
mod installer_tests;
mod keep_awake;
mod link_download;
mod local_file;
mod local_upload;
mod office_preview;
mod platform_overlay;
mod task_sound;
mod terminal_install;
mod terminal_open;
mod zaiwen_sso;
use keep_awake::KeepAwakeState;

type DaemonState = std::sync::Arc<daemon::DaemonLifecycle>;

/// Set when the user picks Quit from the tray menu. While false, closing the
/// main window only hides to tray; while true, the close is allowed so
/// `app.exit()` can actually terminate the process.
static QUIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
async fn daemon_connection(
    webview: tauri::Webview,
    state: tauri::State<'_, DaemonState>,
) -> Result<daemon::ConnectionInfo, String> {
    companion::authorized(webview.label())?;
    state.ensure().await
}

#[tauri::command]
fn current_data_directory(
    webview: tauri::Webview,
) -> Result<data_directory::DataDirectoryInfo, String> {
    companion::authorized(webview.label())?;
    Ok(data_directory::current())
}

#[tauri::command]
async fn choose_data_directory(
    webview: tauri::Webview,
    app: tauri::AppHandle,
    state: tauri::State<'_, DaemonState>,
) -> Result<String, String> {
    companion::authorized(webview.label())?;
    data_directory::choose_and_migrate(app, state.inner().clone()).await
}

/// Hold a native sleep-prevention lease only while a user-enabled task runs.
/// macOS uses its built-in caffeinate utility, avoiding an extra native
/// dependency and keeping the lease tied to the desktop process lifecycle.
#[tauri::command]
fn set_keep_awake(state: tauri::State<'_, KeepAwakeState>, enabled: bool) -> Result<(), String> {
    state.set_enabled(enabled)
}

#[tauri::command]
async fn prepare_daemon_update(state: tauri::State<'_, DaemonState>) -> Result<(), String> {
    state.prepare_update().await
}

#[tauri::command]
async fn cancel_daemon_update(state: tauri::State<'_, DaemonState>) -> Result<(), String> {
    state.cancel_update().await
}

#[tauri::command]
async fn wait_for_daemon_exit(state: tauri::State<'_, DaemonState>) -> Result<(), String> {
    state.wait_for_exit().await
}

#[tauri::command]
fn open_local_file(
    app: tauri::AppHandle,
    path: String,
    workspace_path: String,
) -> Result<(), String> {
    local_file::open(&app, &path, &workspace_path)
}

#[tauri::command]
fn reveal_local_file(
    app: tauri::AppHandle,
    path: String,
    workspace_path: String,
) -> Result<(), String> {
    local_file::reveal(&app, &path, &workspace_path)
}

#[tauri::command]
fn local_path_kind(
    path: String,
    workspace_path: String,
) -> Result<local_file::LocalTargetKind, String> {
    local_file::target_kind(&path, &workspace_path)
}

#[tauri::command]
fn read_local_text_file(
    path: String,
    workspace_path: String,
) -> Result<local_file::LocalTextFile, String> {
    local_file::read_text(&path, &workspace_path)
}

#[tauri::command]
fn write_local_text_file(
    path: String,
    content: String,
    workspace_path: String,
) -> Result<(), String> {
    local_file::write_text(&path, &content, &workspace_path)
}

#[tauri::command]
fn read_local_file_preview(
    path: String,
    workspace_path: String,
) -> Result<local_file::LocalFilePreview, String> {
    local_file::read_preview(&path, &workspace_path)
}

#[tauri::command]
async fn convert_office_preview(
    app: tauri::AppHandle,
    path: String,
    workspace_path: String,
) -> Result<office_preview::OfficePdfPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        office_preview::convert(&app, &path, &workspace_path)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn office_preview_capabilities() -> office_preview::OfficePreviewCapabilities {
    office_preview::capabilities()
}

#[tauri::command]
fn read_image_preview(path: String) -> Result<local_file::LocalImagePreview, String> {
    local_file::read_image_preview(&path)
}

#[tauri::command]
async fn open_html_preview(
    state: tauri::State<'_, html_preview::Previews>,
    path: String,
    workspace_path: String,
    network: bool,
) -> Result<html_preview::PreviewHandle, String> {
    state.open_html(&path, &workspace_path, network).await
}

#[tauri::command]
fn close_html_preview(
    state: tauri::State<'_, html_preview::Previews>,
    id: String,
) -> Result<(), String> {
    state.close(&id)
}

#[tauri::command]
async fn open_video_preview(
    webview: tauri::Webview,
    state: tauri::State<'_, html_preview::VideoPages>,
    path: String,
    workspace_path: String,
) -> Result<html_preview::VideoPreviewHandle, String> {
    state
        .page(webview.label())?
        .open_video(&path, &workspace_path)
        .await
}

#[tauri::command]
fn close_video_preview(
    webview: tauri::Webview,
    state: tauri::State<'_, html_preview::VideoPages>,
    id: String,
) -> Result<(), String> {
    state.page(webview.label())?.close(&id)
}

#[tauri::command]
async fn save_export_file(
    app: tauri::AppHandle,
    files: tauri::State<'_, export_file::ExportedFiles>,
    file_name: String,
    extension: String,
    filter_name: String,
    contents: String,
) -> Result<Option<String>, String> {
    export_file::save(app, &files, file_name, extension, filter_name, contents).await
}

#[tauri::command]
fn reveal_exported_file(
    app: tauri::AppHandle,
    files: tauri::State<'_, export_file::ExportedFiles>,
    path: String,
) -> Result<(), String> {
    export_file::reveal(&app, &files, &path)
}

#[tauri::command]
fn save_pasted_file(
    app: tauri::AppHandle,
    name: String,
    mime_type: String,
    data_base64: String,
) -> Result<String, String> {
    local_file::save_pasted_file(&app, &name, &mime_type, &data_base64)
}

#[tauri::command]
fn save_dragged_image(app: tauri::AppHandle) -> Result<Option<String>, String> {
    dragged_image::save(&app)
}

#[tauri::command]
async fn browser_open(
    app: tauri::AppHandle,
    view_id: String,
    url: String,
    bounds: browser::BrowserBounds,
    visible: bool,
) -> Result<browser::BrowserState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        browser::open(&app, &view_id, &url, bounds, visible)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn browser_resize(
    app: tauri::AppHandle,
    view_id: String,
    bounds: browser::BrowserBounds,
) -> Result<(), String> {
    browser::resize_current(&app, &view_id, bounds)
}

#[tauri::command]
async fn browser_action(
    app: tauri::AppHandle,
    view_id: String,
    action: String,
) -> Result<browser::BrowserState, String> {
    browser::action(&app, &view_id, &action).await
}

#[tauri::command]
async fn browser_current(
    app: tauri::AppHandle,
    view_id: String,
) -> Result<browser::BrowserState, String> {
    browser::current(&app, &view_id).await
}

#[tauri::command]
fn browser_close(app: tauri::AppHandle, view_id: String) -> Result<(), String> {
    browser::close(&app, &view_id)
}

#[tauri::command]
fn browser_set_visible(
    app: tauri::AppHandle,
    view_id: String,
    visible: bool,
) -> Result<(), String> {
    browser::set_visible(&app, &view_id, visible)
}

#[tauri::command]
async fn context_usage_overlay_open(
    app: tauri::AppHandle,
    bounds: browser::BrowserBounds,
    snapshot: serde_json::Value,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        context_usage_overlay::open(&app, bounds, snapshot)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn context_usage_overlay_update(
    app: tauri::AppHandle,
    bounds: browser::BrowserBounds,
    snapshot: serde_json::Value,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        context_usage_overlay::update(&app, bounds, snapshot)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn context_usage_overlay_close(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || context_usage_overlay::close(&app))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
fn browser_reveal_download(app: tauri::AppHandle, path: String) -> Result<(), String> {
    browser::reveal_download(&app, &path)
}

/// Open only the local device's microphone privacy pane. No caller-supplied
/// URL or daemon RPC: remote clients must manage their own microphone access.
#[tauri::command]
fn open_microphone_settings(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let url = match std::env::consts::OS {
        "macos" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        "windows" => "ms-settings:privacy-microphone",
        _ => return Err("请在系统设置中手动开启麦克风权限".into()),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn browser_evaluate(
    app: tauri::AppHandle,
    view_id: String,
    script: String,
) -> Result<String, String> {
    browser::evaluate(&app, &view_id, script).await
}

#[tauri::command]
fn browser_capabilities() -> browser::BrowserCapabilities {
    browser::capabilities()
}

#[tauri::command]
async fn browser_screenshot(app: tauri::AppHandle, view_id: String) -> Result<String, String> {
    browser::screenshot(&app, &view_id).await
}

pub fn run() {
    let mut context = tauri::generate_context!();
    // The `devtools` cargo feature exists for embedded browser views. Keep the
    // main window's inspector to debug builds, as before the feature was on.
    for window in &mut context.config_mut().app.windows {
        window.devtools.get_or_insert(cfg!(debug_assertions));
    }
    tauri::Builder::default()
        .manage(DaemonState::default())
        .manage(KeepAwakeState::default())
        .manage(companion::CompanionState::default())
        .manage(html_preview::Previews::default())
        .manage(html_preview::VideoPages::default())
        .manage(export_file::ExportedFiles::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(|invoke| {
            let webview_label = invoke.message.webview_ref().label();
            if webview_label == "context-usage-overlay"
                || (webview_label == "platform-overlay"
                    && !platform_overlay::allowed_command(webview_label, invoke.message.command()))
            {
                invoke
                    .resolver
                    .reject("Commands are unavailable to overlay webviews");
                return true;
            }
            if webview_label == "companion" && !companion::allowed_command(invoke.message.command())
            {
                invoke
                    .resolver
                    .reject("Command is unavailable to the companion window");
                return true;
            }
            let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
                task_sound::play_task_sound,
                companion::companion_get_prefs,
                companion::companion_set_mode,
                companion::companion_expand,
                companion::companion_open_main,
                companion::companion_context_menu,
                daemon_connection,
                current_data_directory,
                choose_data_directory,
                terminal_install::terminal_install_status,
                terminal_install::install_terminal_command,
                terminal_open::open_terminal,
                set_keep_awake,
                prepare_daemon_update,
                cancel_daemon_update,
                wait_for_daemon_exit,
                open_local_file,
                reveal_local_file,
                file_link_actions::save_local_file_as,
                file_link_actions::file_open_applications,
                file_link_actions::open_local_file_with,
                link_download::save_external_link_as,
                local_path_kind,
                read_local_text_file,
                write_local_text_file,
                read_local_file_preview,
                local_upload::local_upload_file_info,
                local_upload::read_local_upload_chunk,
                convert_office_preview,
                office_preview_capabilities,
                open_html_preview,
                close_html_preview,
                open_video_preview,
                close_video_preview,
                read_image_preview,
                save_pasted_file,
                save_dragged_image,
                save_export_file,
                reveal_exported_file,
                browser_open,
                browser_resize,
                browser_action,
                browser_current,
                browser_close,
                browser_set_visible,
                context_usage_overlay_open,
                context_usage_overlay_update,
                context_usage_overlay_close,
                platform_overlay::platform_overlay_open,
                platform_overlay::platform_overlay_close,
                platform_overlay::platform_overlay_action,
                browser_reveal_download,
                open_microphone_settings,
                apple_speech::apple_speech_available,
                apple_speech::apple_speech_start,
                apple_speech::apple_speech_append,
                apple_speech::apple_speech_finish,
                apple_speech::apple_speech_cancel,
                browser_evaluate,
                browser_screenshot,
                browser_capabilities,
                account_transport::desktop_account_request,
                zaiwen_sso::zaiwen_session_status,
                zaiwen_sso::zaiwen_account_login
            ];
            handler(invoke)
        })
        .setup(|app| {
            setup_tray(app.handle())?;
            companion::install_context_actions(app.handle());
            if let Err(error) = companion::initialize(app.handle()) {
                eprintln!("[miniq] companion unavailable: {error}");
            }
            // A broken menu must not keep the app from starting.
            if let Err(error) = app_menu::setup_app_menu(app.handle()) {
                eprintln!("[miniq] could not install app menu: {error}");
            }
            setup_global_shortcut(app.handle());
            context_usage_overlay::prewarm(app.handle());
            Ok(())
        })
        .on_page_load(|webview, payload| {
            use tauri::Manager;
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                webview
                    .state::<html_preview::VideoPages>()
                    .unload(webview.label());
            }
        })
        .on_window_event(|window, event| {
            use tauri::Manager;
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window
                    .state::<html_preview::VideoPages>()
                    .unload(window.label());
            }
            // Closing the window hides to tray; Quit exits from the tray menu.
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    if QUIT_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    if window.hide().is_ok() {
                        api.prevent_close();
                    }
                }
            }
        })
        .build(context)
        .expect("error while building miniQ desktop")
        .run(|_app, _event| {
            if matches!(_event, tauri::RunEvent::Exit) {
                use tauri::Manager;
                let _ = _app.state::<KeepAwakeState>().set_enabled(false);
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main_window(_app);
            }
        });
}

/// Restore the existing window so its session and child webviews stay intact.
pub(crate) fn show_main_window(app: &tauri::AppHandle) {
    use tauri::Manager;

    let Some(window) = app.get_window("main") else {
        return;
    };
    #[cfg(target_os = "macos")]
    if let Err(error) = app.show() {
        eprintln!("[miniq] could not show application: {error}");
    }
    for result in [window.show(), window.unminimize(), window.set_focus()] {
        if let Err(error) = result {
            eprintln!("[miniq] could not restore main window: {error}");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuickToggleShortcut {
    #[cfg(not(target_os = "windows"))]
    AltSpace,
    CtrlAltSpace,
}

#[cfg(target_os = "windows")]
fn quick_toggle_shortcuts() -> &'static [QuickToggleShortcut] {
    &[QuickToggleShortcut::CtrlAltSpace]
}

#[cfg(not(target_os = "windows"))]
fn quick_toggle_shortcuts() -> &'static [QuickToggleShortcut] {
    &[
        QuickToggleShortcut::AltSpace,
        QuickToggleShortcut::CtrlAltSpace,
    ]
}

/// Registers a global shortcut that toggles the main window from anywhere.
/// Windows reserves Alt+Space for its window menu, so using it there can steal
/// focus after Alt+Tab and prevent the composer from receiving text input.
fn setup_global_shortcut(app: &tauri::AppHandle) {
    use tauri::Manager;
    use tauri_plugin_global_shortcut::{
        Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
    };

    if let Err(e) = app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, _triggered, event| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                let Some(window) = app.get_window("main") else {
                    return;
                };
                let focused = window.is_focused().unwrap_or(false);
                if window.is_visible().unwrap_or(false) && focused {
                    let _ = window.hide();
                } else {
                    show_main_window(app);
                }
            })
            .build(),
    ) {
        eprintln!("[miniq] global-shortcut unavailable: {e}; continuing without quick-toggle");
        return;
    }

    for candidate in quick_toggle_shortcuts() {
        let shortcut = match candidate {
            #[cfg(not(target_os = "windows"))]
            QuickToggleShortcut::AltSpace => Shortcut::new(Some(Modifiers::ALT), Code::Space),
            QuickToggleShortcut::CtrlAltSpace => {
                Shortcut::new(Some(Modifiers::ALT | Modifiers::CONTROL), Code::Space)
            }
        };
        match app.global_shortcut().register(shortcut) {
            Ok(()) => {
                eprintln!("[miniq] quick-toggle registered: {shortcut}");
                return;
            }
            Err(e) => eprintln!("[miniq] shortcut {shortcut} unavailable: {e}"),
        }
    }
    eprintln!("[miniq] no quick-toggle shortcut available; continuing without it");
}

#[cfg(test)]
mod quick_toggle_tests {
    use super::{quick_toggle_shortcuts, QuickToggleShortcut};

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_does_not_register_the_system_alt_space_shortcut() {
        assert_eq!(
            quick_toggle_shortcuts(),
            &[QuickToggleShortcut::CtrlAltSpace]
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn other_desktops_keep_alt_space_with_a_ctrl_alt_fallback() {
        assert_eq!(
            quick_toggle_shortcuts(),
            &[
                QuickToggleShortcut::AltSpace,
                QuickToggleShortcut::CtrlAltSpace,
            ]
        );
    }
}

fn setup_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::TrayIconBuilder;

    let show = MenuItemBuilder::with_id("show", "显示 miniQ").build(app)?;
    let companion = MenuItemBuilder::with_id("show-companion", "Show companion").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "退出 miniQ").build(app)?;
    let menu = MenuBuilder::new(app)
        .item(&show)
        .item(&companion)
        .separator()
        .item(&quit)
        .build()?;

    TrayIconBuilder::with_id("miniq-tray")
        .icon(app.default_window_icon().expect("bundled icon").clone())
        .tooltip("miniQ")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main_window(app),
            "show-companion" => {
                let app = app.clone();
                // WebView2 requires creating webviews outside synchronous event handlers.
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = companion::show(&app) {
                        eprintln!("[miniq] could not show companion: {error}");
                    }
                });
            }
            "quit" => {
                request_quit(app);
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}

pub(crate) fn request_quit(app: &tauri::AppHandle) {
    use tauri::Manager;

    if QUIT_REQUESTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let state = app.state::<DaemonState>().inner().clone();
    state.begin_shutdown();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = state.shutdown().await {
            eprintln!("[miniq] could not stop daemon during exit: {error}");
        }
        app.exit(0);
    });
}
