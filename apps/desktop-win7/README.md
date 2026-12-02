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
- Native approvals/questions: a single non-modal owned window lists all pending requests, preserves per-request answer drafts, and shows complete scrollable request JSON (risk, reason, tool input, question options/descriptions and defaults). Approvals offer only approve-once/reject through `approval.resolve`; questions submit selected labels and optional free text as the daemon's string `answer` through `question.resolve`. Multi-select answers use newline-separated labels, not a new choices RPC schema. Repeated clicks are blocked while submitting; RPC failures retain the request and draft for retry.
- Session selection/creation is disabled until a send receipt arrives; programmatic snapshot reloads wait for that receipt without discarding editor input. Terminal turn events invalidate that turn's pending interactions, and the next running lifecycle clears old terminal feedback. Complete interaction submission errors appear in the scrollable details, not the short status label.
- `session.open` restores pending approvals/questions, queued messages and session status before replaying newer events. Session generations isolate old responses, and independent RPC tasks prevent slow history requests from blocking approval submission. Send responses distinguish `message` from `queued`; queued content is visible in the transcript, while actual `message_created` events display started messages. Late send responses do not replace waiting/failure status or resurrect a queue already updated by events.
- Native model settings: API URL, password-masked API key, protocol, editable model ID and optional catalog query. An unconfigured first launch opens settings automatically. Blank keys preserve a saved key only for the same address; clearing a key is explicit. Settings use the daemon's existing persistence, not a second configuration file.
- API keys remain persisted across restarts and same-address model changes until replaced or explicitly deleted on save; the form shows saved-key status but never echoes the original key, so a blank input does not mean no key is saved. Changing the API address requires a new key or explicit deletion.
- Saving changes the global provider and, when settings were opened from a session, updates that session's model/protocol. Other historical session selections are not overwritten. The header reads the active session's actual effective model; model catalog access is not an inference connection test.
- Refreshed native layout includes a welcome guide, Chinese role names, system-DPI-scaled main-window spacing, Segoe UI, minimum size and high-contrast system colors. Release-mode GUI launches and daemon spawning do not create a console window; debug builds retain console diagnostics. Release builds use the GUI subsystem, so command-line stdout/stderr diagnostics are not guaranteed to be visible.
- Native system tray: restore the chat window, open the data directory, and exit. Closing the main window hides it when the tray is available.
- Native file preview: UTF-8 text up to 8 MiB in a read-only Win32 EDIT control; oversized or incompletely loaded text is rejected rather than silently truncated. HTML is shown as source text only, not rendered or executed.
- Image preview: PNG/JPEG/GIF/BMP decoded with GDI+ and scaled to the window. GIF is a static first-frame preview, not animation. Actual decoding depends on the system runtime and has not been validated on Win7.
- PDF: opened through the system's associated viewer, not rendered inside miniQ; an installed PDF viewer is required.
- GDI screenshot and SendInput mouse/keyboard helper functions exist, but are not connected to the native chat RPC/UI. They are not advertised as available agent automation capabilities.

## Build

The commands below target Windows 7 specifically. Development type checks and focused tests can also run on the installed host toolchain, but those do not establish Win7 compatibility. This UI change has not been built for the Win7 target or tested on a physical Win7 machine; installer readiness remains unverified.

From `apps/desktop-win7`, install the pinned nightly with `rust-src` and build the standard library for the Win7 target:

```text
rustup toolchain install nightly-2026-11-29 --profile minimal --component rust-src
cargo +nightly-2026-11-29 check --locked -Z build-std --target x86_64-win7-windows-msvc
cargo +nightly-2026-11-29 test --locked -Z build-std --target x86_64-win7-windows-msvc
```

This crate has its own lockfile and workspace boundary. Do not run these commands from the repository root.

## Build an installer

On a Windows build machine with the Win7 Rust target, the MSVC linker, Node.js 22 or newer, and Inno Setup 6.4.3 installed:

```powershell
cd apps/desktop-win7
.\installer\build-win7.ps1
```

The script is intended to build the Win7 host and daemon, stage both executables together, and produce `dist/miniq-legacy-win7-setup.exe`. It was **not executed in this change**, and no resulting installer is claimed as verified. The exact binaries and installer must be validated on Windows 7 SP1 before distribution. The installer intentionally contains no embedded browser, WebView2, or modern Tauri runtime.

### Runtime and installer safeguards

- A missing `VCRUNTIME140.dll` error occurs before Rust application code can start. The Win7 packaging script now applies `-C target-feature=+crt-static` to **both** executable builds and their rebuilt standard library/native dependencies, rather than relying on a VC Redistributable already present on the build runner.
- The setting is scoped to the Win7 target and restored after the script finishes, including failure paths. Global `RUSTFLAGS` or `CARGO_ENCODED_RUSTFLAGS` overrides are rejected rather than silently bypassing the policy. Other platform builds are not changed.
- Before staging or running Inno Setup, a Node.js PE validator examines both binaries' ordinary and delay-load DLL imports. External VC/UCRT imports cause packaging to fail. This checks direct imports, not arbitrary DLLs loaded at runtime, all Win7 API availability, or transitive system dependencies.
- CI runs the same packaging-contract/PE-parser tests and uses static CRT for the Win7 Rust tests. A modern runner's successful launch alone is not proof of clean Win7 compatibility.
- The optional installer documentation action explicitly opens the bundled Markdown in Windows Notepad. It no longer uses the `isreadme` action, which depends on a `.md` association not normally present on Win7.
- An already downloaded installer is not repaired by these source changes: new verified binaries must be built and packaged. Do not download individual runtime DLLs from third-party DLL sites.

Run the non-compiling packaging regression tests from `apps/desktop-win7`:

```text
node --test installer/check-pe-runtime.node-test.mjs installer/packaging.node-test.mjs
```

Final acceptance still requires installing the rebuilt package on clean Windows 7 SP1 x64 without a preinstalled VC Redistributable, starting both processes, testing SQLite and HTTPS model requests, and checking exit/uninstall behavior. No such acceptance is claimed here.

## Deliberate limitations

- No embedded browser or CEF provisioning/selection path exists. Native preview is not a browser substitute.
- Approval actions are deliberately limited to once/reject: no persistent authorization rules or session-wide grants. The interaction window is a native plain-control UI, not the modern desktop's rich cards; long option labels and complete descriptions remain available in the scrollable details. Question deadlines/defaults are shown from the daemon payload; this client does not implement a separate local auto-answer timer.
- Model settings are a single global provider, not a multi-provider account manager. Models can be entered manually when catalog access is unavailable. Invalid credentials or unsupported inference APIs are reported when the provider is actually used.
- Chat remains plain text rather than rich Markdown/message bubbles. Settings use a fixed-size native form; per-monitor DPI changes and full dark-mode styling are not implemented.
- Screenshot and input helpers are not RPC-integrated, and toast notifications are not provided.
- No signed automatic update flow exists. Update helpers only describe a manifest/staging path, verify SHA-256, and launch a local installer; SHA-256 is an integrity hash, **not a digital signature** or publisher authentication. No integrated download/verification/automatic-upgrade UI is provided.
- Win7 target compilation, physical-device testing, graphics/input permissions, daemon/dependency compatibility, and installer acceptance remain unverified. No Win7 acceptance suite is claimed to have passed.

The daemon host uses `MINIQ_WIN7_DAEMON_PATH` or a bundled `miniq-daemon.exe` next to the host executable. `--check-runtime` checks the daemon binary's availability; it is not a Win7 compatibility certification.
