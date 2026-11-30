//! Optional desktop companion. All window labels and destinations are fixed here.
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::menu::ContextMenu;
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow};

const LABEL: &str = "companion";
const PREFS_FILE: &str = "companion-prefs.json";
/// Collapsed window just fits the 64px avatar plus badge/tooltip room.
const COLLAPSED: (f64, f64) = (96.0, 96.0);
/// Expanded window: 360px panel + 10px transparent gutter for its shadow; extra
/// height leaves room for the auto-height panel (max 460px) and its menus.
const EXPANDED: (f64, f64) = (380.0, 520.0);
/// Collapsed top-left before expanding, so collapsing returns the avatar exactly.
static COLLAPSED_ANCHOR: Mutex<Option<Point>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Hidden,
    Dots,
    Pet,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    position: Option<Point>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct Point {
    x: i32,
    y: i32,
}

#[derive(Clone, Copy, Debug)]
struct Bounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Default)]
pub struct CompanionState(Mutex<Prefs>);

pub(crate) fn authorized(label: &str) -> Result<(), String> {
    if matches!(label, "main" | LABEL) {
        Ok(())
    } else {
        Err("Companion commands require the main or companion window".into())
    }
}

/// App commands are unrestricted by Tauri unless build.rs generates their ACL.
/// Explicitly guard this window before the existing generated invoke handler.
pub(crate) fn allowed_command(command: &str) -> bool {
    matches!(
        command,
        "daemon_connection"
            | "companion_get_prefs"
            | "companion_set_mode"
            | "companion_expand"
            | "companion_open_main"
            | "companion_context_menu"
    )
}

fn read_prefs(app: &tauri::AppHandle) -> Prefs {
    app.path()
        .app_config_dir()
        .ok()
        .and_then(|dir| std::fs::read(dir.join(PREFS_FILE)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_prefs(app: &tauri::AppHandle, prefs: &Prefs) -> Result<(), String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Keep configuration separate from daemon preferences and sound settings.
    let tmp = dir.join("companion-prefs.tmp");
    std::fs::write(&tmp, serde_json::to_vec(prefs).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    std::fs::rename(tmp, dir.join(PREFS_FILE)).map_err(|e| e.to_string())
}

// Physical desktop coordinates support monitors left/above the primary display.
// Clamp the full window to the nearest monitor's work area after unplugging one.
fn clamp_position(point: Point, size: (u32, u32), monitors: &[Bounds]) -> Point {
    monitors
        .iter()
        .map(|b| {
            let right = (i64::from(b.x) + i64::from(b.width.saturating_sub(size.0)))
                .min(i64::from(i32::MAX));
            let bottom = (i64::from(b.y) + i64::from(b.height.saturating_sub(size.1)))
                .min(i64::from(i32::MAX));
            let p = Point {
                x: i64::from(point.x).clamp(i64::from(b.x), right) as i32,
                y: i64::from(point.y).clamp(i64::from(b.y), bottom) as i32,
            };
            let distance = (i128::from(p.x) - i128::from(point.x)).pow(2)
                + (i128::from(p.y) - i128::from(point.y)).pow(2);
            (distance, p)
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, p)| p)
        .unwrap_or(Point { x: 0, y: 0 })
}

fn fit_window(window: &WebviewWindow, expanded: bool, saved: Option<Point>) -> Result<(), String> {
    let monitors = window.available_monitors().map_err(|e| e.to_string())?;
    let bounds: Vec<_> = monitors
        .iter()
        .map(|monitor| {
            let area = monitor.work_area();
            Bounds {
                x: area.position.x,
                y: area.position.y,
                width: area.size.width,
                height: area.size.height,
            }
        })
        .collect();
    let current = window.outer_position().map_err(|e| e.to_string())?;
    let point = saved.unwrap_or(Point {
        x: current.x,
        y: current.y,
    });
    // Find the nearest work area first, then apply that monitor's scale and size.
    let nearest = clamp_position(point, (1, 1), &bounds);
    let target = monitors.iter().find(|m| {
        let b = m.work_area();
        i64::from(nearest.x) >= i64::from(b.position.x)
            && i64::from(nearest.x) < i64::from(b.position.x) + i64::from(b.size.width)
            && i64::from(nearest.y) >= i64::from(b.position.y)
            && i64::from(nearest.y) < i64::from(b.position.y) + i64::from(b.size.height)
    });
    let scale = target
        .map(|m| m.scale_factor())
        .unwrap_or(window.scale_factor().map_err(|e| e.to_string())?);
    let logical = if expanded { EXPANDED } else { COLLAPSED };
    let mut size = (
        (logical.0 * scale).round() as u32,
        (logical.1 * scale).round() as u32,
    );
    let point = if let Some(monitor) = target {
        let b = monitor.work_area();
        size = (size.0.min(b.size.width), size.1.min(b.size.height));
        clamp_position(
            point,
            size,
            &[Bounds {
                x: b.position.x,
                y: b.position.y,
                width: b.size.width,
                height: b.size.height,
            }],
        )
    } else {
        clamp_position(point, size, &bounds)
    };
    window
        .set_size(PhysicalSize::new(size.0, size.1))
        .map_err(|e| e.to_string())?;
    window
        .set_position(PhysicalPosition::new(point.x, point.y))
        .map_err(|e| e.to_string())
}

pub(crate) fn initialize(app: &tauri::AppHandle) -> Result<(), String> {
    let prefs = read_prefs(app);
    *app.state::<CompanionState>()
        .0
        .lock()
        .map_err(|e| e.to_string())? = prefs.clone();
    if prefs.mode != Mode::Hidden {
        show(app)?;
    }
    Ok(())
}

pub(crate) fn show(app: &tauri::AppHandle) -> Result<(), String> {
    let state = app.state::<CompanionState>();
    let mut prefs = state.0.lock().map_err(|e| e.to_string())?;
    if prefs.mode == Mode::Hidden {
        prefs.mode = Mode::Pet; // tray click is explicit opt-in
        save_prefs(app, &prefs)?;
    }
    let position = prefs.position;
    drop(prefs);
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => {
            let builder = tauri::WebviewWindowBuilder::new(
                app,
                LABEL,
                WebviewUrl::App("index.html?companion".into()),
            )
            .title("miniQ companion")
            .inner_size(COLLAPSED.0, COLLAPSED.1)
            .decorations(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .visible(false)
            .shadow(false)
            .devtools(cfg!(debug_assertions))
            .on_navigation(|url| {
                let local = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                    || (matches!(url.scheme(), "http" | "https")
                        && url.host_str() == Some("tauri.localhost"))
                    || (cfg!(debug_assertions)
                        && url.scheme() == "http"
                        && url.host_str() == Some("localhost")
                        && url.port() == Some(1420));
                local && url.query_pairs().any(|(key, _)| key == "companion")
            });
            // macOS transparency relies on `macOSPrivateApi` (enabled in tauri.conf.json).
            // That only blocks Mac App Store submission; miniQ ships outside the store.
            let builder = builder.transparent(true);
            let window = builder.build().map_err(|e| e.to_string())?;
            let handle = app.clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::Moved(position) = event {
                    let state = handle.state::<CompanionState>();
                    if let Ok(mut prefs) = state.0.lock() {
                        prefs.position = Some(Point {
                            x: position.x,
                            y: position.y,
                        });
                        let _ = save_prefs(&handle, &prefs);
                    };
                }
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    if crate::QUIT_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    api.prevent_close();
                    let _ = set_mode(&handle, Mode::Hidden);
                }
            });
            window
        }
    };
    // show() always renders collapsed: return to the pre-expand anchor if one is pending.
    let anchor = COLLAPSED_ANCHOR.lock().ok().and_then(|mut a| a.take());
    fit_window(&window, false, anchor.or(position))?;
    window.show().map_err(|e| e.to_string())?; // never set_focus on passive show
    app.emit("companion:prefs", snapshot(app)?)
        .map_err(|e| e.to_string())
}

fn snapshot(app: &tauri::AppHandle) -> Result<Prefs, String> {
    Ok(app
        .state::<CompanionState>()
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .clone())
}

fn set_mode(app: &tauri::AppHandle, mode: Mode) -> Result<Prefs, String> {
    {
        let state = app.state::<CompanionState>();
        let mut prefs = state.0.lock().map_err(|e| e.to_string())?;
        let mut next = prefs.clone();
        next.mode = mode;
        save_prefs(app, &next)?;
        *prefs = next;
    }
    if mode == Mode::Hidden {
        if let Some(window) = app.get_webview_window(LABEL) {
            window.hide().map_err(|e| e.to_string())?;
        }
    } else {
        show(app)?;
    }
    let prefs = snapshot(app)?;
    if mode == Mode::Hidden {
        app.emit("companion:prefs", &prefs)
            .map_err(|e| e.to_string())?;
    }
    Ok(prefs)
}

#[tauri::command]
pub fn companion_get_prefs(
    app: tauri::AppHandle,
    webview: tauri::Webview,
) -> Result<Prefs, String> {
    authorized(webview.label())?;
    snapshot(&app)
}

#[tauri::command]
pub async fn companion_set_mode(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    mode: Mode,
) -> Result<Prefs, String> {
    authorized(webview.label())?;
    set_mode(&app, mode)
}

/// Which edge the expanded panel is pinned to, so the UI can align inside the window.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExpandLayout {
    align_right: bool,
    align_bottom: bool,
}

/// Grow toward the work-area centre: an avatar on the right/bottom half keeps
/// its right/bottom edge, so the panel opens leftward/upward.
fn expand_origin(
    position: Point,
    collapsed: (u32, u32),
    expanded: (u32, u32),
    area: Bounds,
) -> (Point, ExpandLayout) {
    let centre_x = i64::from(position.x) + i64::from(collapsed.0) / 2;
    let centre_y = i64::from(position.y) + i64::from(collapsed.1) / 2;
    let layout = ExpandLayout {
        align_right: centre_x > i64::from(area.x) + i64::from(area.width) / 2,
        align_bottom: centre_y > i64::from(area.y) + i64::from(area.height) / 2,
    };
    let shift = |origin: i32, small: u32, large: u32, flip: bool| -> i32 {
        if flip {
            (i64::from(origin) + i64::from(small) - i64::from(large))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        } else {
            origin
        }
    };
    (
        Point {
            x: shift(position.x, collapsed.0, expanded.0, layout.align_right),
            y: shift(position.y, collapsed.1, expanded.1, layout.align_bottom),
        },
        layout,
    )
}

#[tauri::command]
pub fn companion_expand(window: WebviewWindow, expanded: bool) -> Result<ExpandLayout, String> {
    if window.label() != LABEL {
        return Err("Only companion can resize itself".into());
    }
    let mut anchor = COLLAPSED_ANCHOR.lock().map_err(|e| e.to_string())?;
    if !expanded {
        let restore = anchor.take();
        drop(anchor);
        fit_window(&window, false, restore)?;
        return Ok(ExpandLayout::default());
    }
    let position = window.outer_position().map_err(|e| e.to_string())?;
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let point = Point {
        x: position.x,
        y: position.y,
    };
    // Re-expanding while already expanded keeps the original collapsed anchor.
    if anchor.is_none() {
        *anchor = Some(point);
    }
    drop(anchor);
    let monitor = window.current_monitor().map_err(|e| e.to_string())?;
    let (origin, layout) = match monitor {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            expand_origin(
                point,
                (size.width, size.height),
                (
                    (EXPANDED.0 * scale).round() as u32,
                    (EXPANDED.1 * scale).round() as u32,
                ),
                Bounds {
                    x: area.position.x,
                    y: area.position.y,
                    width: area.size.width,
                    height: area.size.height,
                },
            )
        }
        None => (point, ExpandLayout::default()),
    };
    fit_window(&window, true, Some(origin))?;
    Ok(layout)
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    tag = "action",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Destination {
    Session {
        session_id: String,
        workspace_id: String,
    },
    Settings,
    Voice {
        workspace_id: String,
        session_id: Option<String>,
    },
}

#[tauri::command]
pub fn companion_open_main(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    destination: Destination,
) -> Result<(), String> {
    authorized(webview.label())?;
    let ids: Vec<&str> = match &destination {
        Destination::Session {
            session_id,
            workspace_id,
        } => vec![session_id, workspace_id],
        Destination::Voice {
            workspace_id,
            session_id,
        } => std::iter::once(workspace_id.as_str())
            .chain(session_id.as_deref())
            .collect(),
        Destination::Settings => vec![],
    };
    if ids
        .iter()
        .any(|id| id.is_empty() || id.len() > 256 || id.chars().any(char::is_control))
    {
        return Err("Invalid companion destination IDs".into());
    }
    app.emit_to("main", "companion:navigate", destination)
        .map_err(|e| e.to_string())?;
    crate::show_main_window(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn position_survives_negative_monitor_and_unplugging() {
        let monitors = [
            Bounds {
                x: -1920,
                y: -200,
                width: 1920,
                height: 1080,
            },
            Bounds {
                x: 0,
                y: 0,
                width: 1440,
                height: 900,
            },
        ];
        assert_eq!(
            clamp_position(Point { x: -1500, y: -100 }, (104, 112), &monitors),
            Point { x: -1500, y: -100 }
        );
        assert_eq!(
            clamp_position(Point { x: -1500, y: -100 }, (360, 540), &monitors[1..]),
            Point { x: 0, y: 0 }
        );
        assert_eq!(
            clamp_position(Point { x: 1400, y: 890 }, (360, 540), &monitors[1..]),
            Point { x: 1080, y: 360 }
        );
    }
    #[test]
    fn oversized_window_and_empty_monitors_are_bounded() {
        assert_eq!(
            clamp_position(
                Point { x: 50, y: 50 },
                (1000, 1000),
                &[Bounds {
                    x: -10,
                    y: -10,
                    width: 100,
                    height: 100
                }]
            ),
            Point { x: -10, y: -10 }
        );
        assert_eq!(
            clamp_position(Point { x: 99, y: 99 }, (100, 100), &[]),
            Point { x: 0, y: 0 }
        );
    }
    #[test]
    fn extreme_saved_coordinates_do_not_overflow() {
        let monitor = Bounds {
            x: i32::MIN,
            y: i32::MIN,
            width: 1080,
            height: 1920,
        };
        assert_eq!(
            clamp_position(
                Point {
                    x: i32::MAX,
                    y: i32::MAX
                },
                (104, 112),
                &[monitor]
            ),
            Point {
                x: i32::MIN + 976,
                y: i32::MIN + 1808
            }
        );
    }
    #[test]
    fn expanded_panel_grows_toward_screen_centre() {
        let area = Bounds {
            x: 0,
            y: 0,
            width: 1000,
            height: 800,
        };
        let (p, layout) = expand_origin(Point { x: 10, y: 10 }, (96, 96), (380, 520), area);
        assert_eq!(p, Point { x: 10, y: 10 });
        assert_eq!(layout, ExpandLayout::default());
        let (p, layout) = expand_origin(Point { x: 880, y: 680 }, (96, 96), (380, 520), area);
        assert_eq!(p, Point { x: 596, y: 256 });
        assert!(layout.align_right && layout.align_bottom);
        let (p, _) = expand_origin(Point { x: i32::MIN, y: 0 }, (96, 96), (380, 520), area);
        assert_eq!(p.x, i32::MIN);
    }

    #[test]
    fn prefs_and_command_security() {
        assert_eq!(Prefs::default().mode, Mode::Hidden);
        assert_eq!(
            serde_json::from_str::<Prefs>(r#"{"mode":"hidden"}"#)
                .unwrap()
                .mode,
            Mode::Hidden
        );
        assert!(serde_json::from_str::<Prefs>(r#"{"mode":"unknown"}"#).is_err());
        assert!(authorized("main").is_ok());
        assert!(authorized("companion").is_ok());
        assert!(authorized("browser-1").is_err());
        assert!(!allowed_command("open_local_file"));
        assert!(!allowed_command("browser_evaluate"));
        assert!(allowed_command("companion_open_main"));
    }
}

/// Native popup escapes the 96px companion window instead of clipping an HTML menu.
#[tauri::command]
pub fn companion_context_menu(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    has_session: bool,
) -> Result<(), String> {
    authorized(webview.label())?;
    let window = app
        .get_webview_window(LABEL)
        .ok_or("companion unavailable")?;
    let menu = tauri::menu::MenuBuilder::new(&app)
        .text("companion:open", "打开主窗口")
        .item(
            &tauri::menu::MenuItem::with_id(
                &app,
                "companion:session",
                "打开当前会话",
                has_session,
                None::<&str>,
            )
            .map_err(|e| e.to_string())?,
        )
        .text("companion:new", "新建任务")
        .separator()
        .text("companion:settings", "伙伴设置")
        .text("companion:hide", "隐藏伙伴")
        .build()
        .map_err(|e| e.to_string())?;
    menu.popup(window.as_ref().window().clone()).map_err(|e| e.to_string())
}

pub fn install_context_actions(app: &tauri::AppHandle) {
    app.on_menu_event(|app, event| {
        let action = event.id().as_ref();
        if action == "companion:open" {
            crate::show_main_window(app);
        } else if matches!(
            action,
            "companion:session" | "companion:new" | "companion:settings" | "companion:hide"
        ) {
            let _ = app.emit_to(LABEL, "companion:context-action", action);
        }
    });
}
