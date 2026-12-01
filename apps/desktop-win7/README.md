# miniQ Legacy for Windows 7

This is the isolated Windows 7 desktop host. It is intentionally not a member of the root Cargo workspace and does not replace `apps/desktop`.

## Product boundary

- Product id: `com.leadingthink.miniq.win7`
- Application name: `miniQ Legacy`
- Data directory: `%LOCALAPPDATA%\\miniQ-win7`
- Daemon connection record: `%LOCALAPPDATA%\\miniQ-win7\\daemon.json`
- UI: native Win32 controls. There is no embedded browser, CEF runtime, HTML renderer, or WebView2/Tauri host.

## Implemented source paths (not Win7-validated)

- Local daemon lifecycle through `miniq-local`, with an isolated connection record and token-authenticated loopback WebSocket JSON-RPC. Endpoint `Debug` output redacts the token; the connection URL still contains it and must not be logged.
- Native chat UI: refresh/select sessions (`session.list`), open sessions (`session.open`), page older messages (`session.history`), create a workspace/session (`workspace.open`, `session.create`), and send text (`session.sendMessage`). Daemon events update message/streaming status. These source paths are not proof of end-to-end operation on Win7.
- Native system tray: restore the chat window, open the data directory, and exit. Closing the main window hides it when the tray is available.
- Native file preview: UTF-8 text up to 8 MiB in a read-only Win32 EDIT control; oversized or incompletely loaded text is rejected rather than silently truncated. HTML is shown as source text only, not rendered or executed.
- Image preview: PNG/JPEG/GIF/BMP decoded with GDI+ and scaled to the window. GIF is a static first-frame preview, not animation. Actual decoding depends on the system runtime and has not been validated on Win7.
- PDF: opened through the system's associated viewer, not rendered inside miniQ; an installed PDF viewer is required.
- GDI screenshot and SendInput mouse/keyboard helper functions exist, but are not connected to the native chat RPC/UI. They are not advertised as available agent automation capabilities.

## Build

Build/check/test commands below are instructions only and were **not executed in this change**. This implementation has not been compiled for the Win7 target or tested on a physical Win7 machine; neither Win7 compatibility nor installer readiness is established.

From `apps/desktop-win7`, use the Win7-specific Rust target only after provisioning the toolchain and resolving the incomplete lockfile:

```text
cargo check --target x86_64-win7-windows-msvc
cargo test --target x86_64-win7-windows-msvc
```

This crate has its own lockfile and workspace boundary. Do not run these commands from the repository root. The lockfile root dependency list now matches the manifest, but the existing lockfile has no `sha2` package record for the declared `0.10` requirement. No version, transitive dependency record, or checksum has been invented; dependency resolution remains required before a reproducible build can be claimed.

## Build an installer

On a Windows build machine with the Win7 Rust target, the MSVC linker, and Inno Setup 6 installed:

```powershell
cd apps/desktop-win7
.\installer\build-win7.ps1
```

The script is intended to build the Win7 host and daemon, stage both executables together, and produce `installer/dist/miniq-legacy-win7-setup.exe`. It was **not executed in this change**, and no resulting installer is claimed as verified. The exact binaries and installer must be validated on Windows 7 SP1 before distribution. The installer intentionally contains no embedded browser, WebView2, or modern Tauri runtime.

## Deliberate limitations

- No embedded browser or CEF provisioning/selection path exists. Native preview is not a browser substitute.
- Authorization/approval and question/answer UI are missing. Events only display a waiting status; this client cannot approve requests or submit answers.
- Model/provider configuration UI is missing. Chat depends on a daemon that is already configured appropriately.
- Screenshot and input helpers are not RPC-integrated, and toast notifications are not provided.
- No signed automatic update flow exists. Update helpers only describe a manifest/staging path, verify SHA-256, and launch a local installer; SHA-256 is an integrity hash, **not a digital signature** or publisher authentication. No integrated download/verification/automatic-upgrade UI is provided.
- Win7 target compilation, physical-device testing, graphics/input permissions, daemon/dependency compatibility, and installer acceptance remain unverified. No Win7 acceptance suite is claimed to have passed.

The daemon host uses `MINIQ_WIN7_DAEMON_PATH` or a bundled `miniq-daemon.exe` next to the host executable. `--check-runtime` checks the daemon binary's availability; it is not a Win7 compatibility certification.
