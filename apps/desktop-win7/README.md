# 安装升级时的进程退出策略

- 安装器从**新包**临时解出静态 CRT 的宿主作为 `--prepare-install` 助手，不要求旧版本支持新参数，也不启动 daemon、不读取应用配置或使用 `MINIQ_WIN7_DATA_DIR` / `MINIQ_WIN7_DAEMON_PATH`。
- 只匹配当前安装目录内 `miniq-desktop-win7.exe` / `miniq-daemon.exe` 的规范化完整映像路径，不按同名杀进程。现代 miniQ、djQ、其他安装目录及外部文件占用者不在关闭范围。
- 新版 GUI 接收专用消息（包括隐藏窗口），等当前 dispatch/模态操作退栈后销毁窗口，UI 返回后仅请求同安装目录的 daemon 正常退出。普通 X 仍隐藏至托盘。未关闭的模态操作可能导致超时，需要用户自行关闭或确认强退。
- daemon 正常退出只读取固定 LocalAppData/miniq-win7 连接记录，同时验证映像路径、PID/进程身份及监听端口所有者后调用 `daemon.shutdown`，不使用可能转向外部路径的生命周期强退逻辑。自定义数据目录、缺失/过期记录或 RPC 失败不会被当成已退出；安装器等待后提示失败/确认。
- GUI 正常退出等待最多 12 秒，随后 daemon RPC 每进程最多 2 秒，再等待最多 12 秒。旧版忽略专用消息（其 WM_CLOSE 只隐藏），超时后明确询问：强退可能丢失未发送草稿、中断任务。默认“否”，只有明确“是”才开启定向强退，随后最多等待 5 秒。
- 静默安装永不强退；`/NOCLOSEAPPLICATIONS` 只检查，不发送退出消息、RPC 或强退。仍占用或权限不足则失败。禁用 Inno 通用 Restart Manager 关闭和重启，不强退外部 locker。
- `InitializeSetup` 在运行退出助手和安装文件前拒绝 `/CLOSEAPPLICATIONS`、`/FORCECLOSEAPPLICATIONS`、`/RESTARTAPPLICATIONS`，不区分大小写，包括 `=`, `=no`, `=false` 等带值形式；与禁止参数同时传入禁用参数也仍然失败，不依赖参数顺序。Inno Setup 6.4.3 的裸开关会覆盖上述禁用配置，带 `=` 的形式也被本安装器保守拒绝。
- 同时拒绝 `/LOADINF=...`（以及裸 `/LOADINF`）：Inno 6.4.3 会从 INF 的 `[Setup]` 读取 `CloseApplications`、`ForceCloseApplications` 和 `RestartApplications`，不能用它绕过命令行保护。请直接传入 `/DIR=...` 等普通安装参数。正常 `/NOCLOSEAPPLICATIONS`、`/NOFORCECLOSEAPPLICATIONS`、`/NORESTARTAPPLICATIONS` 不受影响。
- 非法参数会记录明确错误并终止初始化，返回非零退出码；`/SILENT`、`/VERYSILENT` 或 `/SUPPRESSMSGBOXES` 不会放行（抑制弹窗只影响错误显示，可用 `/LOG` 查看原因）。
- 进程查询权限失败不是“不存在”；强退前重新核验完整路径和创建时间，并持有原始进程句柄防 PID 复用。退出后重新扫描以拒绝新出现的进程，并独占打开两个 EXE 和 README 检查共享锁/写权限。最后检查与实际复制之间不能提供系统级原子锁；此间若又有占用，Inno 仍应报文件复制错误，不能绕过占用者。
- 自动测试只生成并结束测试自身的临时子进程；不执行安装、不结束正在使用的 miniQ。Inno 源语法测试仅在临时目录使用假负载编译并清理，不代表真实 Win7 交互升级验收。

# miniQ Legacy for Windows 7

This is the isolated Windows 7 desktop host. It is intentionally not a member of the root Cargo workspace and does not replace `apps/desktop`.

## Product boundary

- Product id: `com.leadingthink.miniq.win7`
- Application name: `miniQ Legacy`
- Data directory: `%LOCALAPPDATA%\\miniQ-win7`
- Daemon connection record: `%LOCALAPPDATA%\\miniQ-win7\\daemon.json`
- UI: lightweight custom-drawn Win32 + GDI/GDI+ GUI kit (double-buffered anti-aliased vector chrome, rounded owner-draw buttons/session rows, rich Markdown chat canvas, light/dark themes, and borderless native text editors for full CJK IME & clipboard support). There is no embedded browser, CEF runtime, HTML renderer, or WebView2/Tauri host.

## Implemented source paths (not Win7-validated)

- **审批模式 → 完全授权（受限）**：由本地用户逐会话确认。后台新增的自动批准仅限调整同一会话/代理拥有的现有 PTY 尺寸，不自动安装、执行 Shell、终止进程或放开外部路径，也不处理已弹出的审批。关闭后显式改为手动审批，不继承全局设置。Win7 SP1 没有系统 ConPTY，连接到 Win7 本机后台时，此白名单操作可能不可用；未以扩大授权来补偿平台限制。

- Local daemon lifecycle through `miniq-local`, with an isolated connection record and token-authenticated loopback WebSocket JSON-RPC. Endpoint `Debug` output redacts the token; the connection URL still contains it and must not be logged.
- Native chat UI: refresh/select sessions (`session.list`), open sessions (`session.open`), page older messages (`session.history`), create a workspace/session (`workspace.open`, `session.create`), and send text and local attachments (`session.sendMessage`). Daemon events update message/streaming status. Transcript rendering omits records with neither visible text nor attachments instead of leaving blank role headings. The custom chat canvas routes wheel input by pointer position even when the editor has focus, and its narrow visual scrollbar has a wider drag target. A session whose history cannot be opened remains deletable after loading ends, while active work, pending interactions, queued work, sends, and attachment preparation still block deletion. These source paths are not proof of end-to-end operation on Win7.
- All native text fields share Ctrl+A/C/X/V/Z handling for select all, copy, cut, paste and undo, including the editable model selector, session-title dialog and question answers. Read-only history/details/previews allow selection and copying; password fields retain native copy/cut protection. AltGr, IME input, navigation and Enter continue through the original EDIT procedure. Clipboard operations and the single-level undo buffer remain owned by Win32, with no custom multi-step undo/redo history. Chat Ctrl+V and Shift+Insert use the same attachment-aware WM_PASTE route once. Windows-native tests cover selection, replacement/undo, command routing and read-only/password controls without overwriting the user's clipboard; Win7 hardware acceptance is still required.
- Native approvals/questions: a single non-modal owned window lists all pending requests, preserves per-request answer drafts, and presents risk, reason, tool input, question options/descriptions and defaults as a Chinese user-facing summary. The complete request JSON remains below a clearly marked diagnostic section so unknown fields are never discarded. Approval requests show only **允许本次操作/不允许** with an explicit one-request explanation; questions show only their choices, optional text input and **提交上述答案** with its effect explained. Approvals resolve through `approval.resolve`; questions submit selected labels and optional free text as the daemon's string `answer` through `question.resolve`. Multi-select answers use newline-separated labels, not a new choices RPC schema. Repeated clicks are blocked while submitting; RPC failures retain the request and draft for retry.
- Session selection/creation is disabled until a send receipt arrives; programmatic snapshot reloads wait for that receipt without discarding editor input. Terminal turn events invalidate that turn's pending interactions, and the next running lifecycle clears old terminal feedback. Complete interaction submission errors appear in the scrollable details, not the short status label.
- `session.open` restores pending approvals/questions, queued messages and session status before replaying newer events. Session generations isolate old responses, and independent RPC tasks prevent slow history requests from blocking approval submission. Send responses distinguish `message` from `queued`; queued content is visible in the transcript, while actual `message_created` events display started messages. Late send responses do not replace waiting/failure status or resurrect a queue already updated by events.
- The session sidebar marks live approval requests as **待审批** and live questions as **待回答**, even when their session has never been opened. A new background approval can show a Windows tray notification; clicking it restores miniQ without changing the open chat. Select the marked session to review and decide on the actual request. A startup or refreshed list that only knows the daemon's shared waiting status shows **待处理**. The Windows notification settings can suppress the tray alert without affecting the sidebar.
- Native model settings: API URL, password-masked API key, protocol, editable model ID and optional catalog query. An unconfigured first launch opens settings automatically. Blank keys preserve a saved key only for the same address; clearing a key is explicit. Settings use the daemon's existing persistence, not a second configuration file.
- API keys remain persisted across restarts and same-address model changes until replaced or explicitly deleted on save; the form shows saved-key status but never echoes the original key, so a blank input does not mean no key is saved. Changing the API address requires a new key or explicit deletion.
- Saving changes the global provider and, when settings were opened from a session, updates that session's model/protocol. Other historical session selections are not overwritten. The header reads the active session's actual effective model; model catalog access is not an inference connection test.
- Custom-drawn lightweight GUI layout: two-column modern shell with tinted sidebar, rounded owner-draw buttons with vector glyphs and live attachment/approval badges, custom-drawn session rows, double-buffered rich chat canvas (welcome hero with quick actions, user/assistant bubbles, Markdown headings/lists/quotes/dark code cards with one-click copy, attachment chips, slim scrollbar), floating rounded composer card with focus ring and `Ctrl+Enter` send shortcut, light/dark theme toggle, `Microsoft YaHei` / `Consolas` ClearType typography, system-DPI scaling, minimum size, and Windows High Contrast fallback. Auxiliary windows share the same custom-drawn button and surface theme. Release-mode GUI launches and daemon spawning do not create a console window; debug builds retain console diagnostics. Release builds use the GUI subsystem, so command-line stdout/stderr diagnostics are not guaranteed to be visible.
- Native system tray: restore the chat window, open the data directory, and exit. Closing the main window hides it when the tray is available.
- Native file preview: UTF-8 text up to 8 MiB in a read-only Win32 EDIT control; oversized or incompletely loaded text is rejected rather than silently truncated. HTML is shown as source text only, not rendered or executed.
- Image preview: PNG/JPEG/GIF/BMP decoded with GDI+ and scaled to the window. GIF is a static first-frame preview, not animation. Actual decoding depends on the system runtime and has not been validated on Win7.
- PDF: opened through the system's associated viewer, not rendered inside miniQ; an installed PDF viewer is required.
- GDI screenshot and SendInput mouse/keyboard helper functions exist, but are not connected to the native chat RPC/UI. They are not advertised as available agent automation capabilities.

## Search across conversations

- Click **搜索全部会话** in the sidebar, enter text and press **搜索** (or Enter in the search field). Search covers saved user/assistant message bodies across all project directories, including older history not loaded in the chat window. It does not search attachment file contents, tool output, reasoning or session titles.
- Each matching conversation appears once, with its current title and newest matching message. Select a result to read/copy the complete message in the scrollable detail pane. **加载更多** retrieves the next 50 matching conversations; results are not silently capped at the first page. Text is matched literally, including Chinese, `%`, `_` and backslashes; ASCII letters are case insensitive.
- Double-click a result or choose **打开对应会话** to open that conversation using the existing navigation and draft-preservation flow. The detail pane shows the matched message even when it is older than the conversation's initial history page; opening a conversation does not automatically scroll to that message.
- Editing the query invalidates outstanding requests and clears the previous result set. A failed next page preserves the current results and retry cursor. Queries run off the UI thread, and search adds no browser, screen-capture, pointer or keyboard automation permissions. Deleted sessions cannot be reopened; rerun the search to refresh results after history changes.
- Portable tests cover literal matching, stable cursor ties, durable history, cross-project pages, stale requests, retry behavior, full Unicode text and RPC parameters. Windows-only tests cover native search controls, pagination, complete detail text, session-opening actions and disconnected/busy gates; these need a Windows runner to execute.

## Native skill library

- Open **技能库** in the sidebar. **总结本次会话** uses the existing daemon background job API to draft a reusable skill from a conversation with a completed turn. Review or edit the complete `SKILL.md`, then click **保存到 miniQ**. Drafting alone does not install a skill; saving uses the shared user skill store under the Win7 data directory, so it remains discoverable after restarting or changing project directories.
- **导入技能目录** imports a skill folder or a folder of skill packages. **导入 SKILL.md** imports that file's whole directory, retaining templates, scripts and references. A complete Markdown code fence around a miniQ-generated `SKILL.md` is normalized during import; arbitrary text before the frontmatter remains invalid. Successful imports use the daemon's refreshed skill list and select the first imported skill immediately. ZIP/other archives must be extracted first. Importing does not move or delete the original folder. For a pending question, import through the skill library and provide its skill name in the question answer; the question window remains a text/choice form.
- Select an installed skill and choose **插入会话调用** to insert its stable skill name into the current conversation input without clearing existing text or sending automatically. The list prefixes every entry with **[启用]** or **[停用]**; separate **启用技能** and **停用技能** buttons make the available state transition explicit while continuing to use the daemon's single persisted enabled state. Drag the vertical divider between the skill list and details to adjust their widths; the native layout preserves minimum usable widths on both sides. Bundled/plugin definitions are read-only; user definitions can be edited without renaming their package and losing its supporting files.
- All RPC and summary polling runs off the UI thread. Unsaved drafts are preserved on failures; replacing a changed draft requires confirmation. Closing the library hides it while a running summary can finish. Failed/missing/foreign-session job responses are not installed or reported as successful saves.
- The composer provides a native **终止** button beside **发送** while the current turn is active. It calls the daemon's session-scoped cancellation endpoint, clears queued follow-ups and stops associated background agents; duplicate clicks are blocked while cancellation is pending.
- Enabled, discovered skill packages grant read access to their own templates/references through file/document read tools outside the workspace. Canonical containment rejects symlink escapes. Disabled/unregistered packages confer no access, and skill import does not grant write or shell permissions. Embedded-browser, screen-capture and input-automation capabilities are unchanged.
- Targeted tests cover full Unicode drafts, summary/save/read/import/enable/cancel RPCs, supporting-file persistence across projects, read-only resource access, scrolled-list selection stability, manual turn cancellation and duplicate-click prevention, separate enable/disable control states, native splitter capture/drag behavior and constrained layout. Native Windows tests still require a Windows runner; physical Windows 7 acceptance is not implied by cross-target type checking.

## Native session management

- The session sidebar provides **重命名** and **删除会话**, using native owned title-entry and default-cancel confirmation dialogs. Dialogs keep the owner's dispatch guard held to prevent nested mutable state access. Titles are trimmed at both ends to match the daemon, preserving complete Unicode and internal whitespace without truncation; blank/NUL titles are rejected.
- Requests capture the target ID and serialize rename/delete operations, with exact `session.rename {sessionId,title} -> {id,title}` and `session.delete {sessionId} -> {deleted:true}` confirmation validation. Failures release the operation for retry without clearing text/attachment drafts. Rename remains available during model execution, but not during pending send receipts, loading, attachment preparation, or another metadata operation.
- Operation errors belong to the target session and remain visible alongside its runtime status when returning to it. A failure for another session does not overwrite the active session's status; retrying clears the target's previous operation error.
- Delete is disabled during pending send/preparation, loading, running/cancelling status, or another metadata operation. Waiting approvals/questions and queued messages remain deletable, matching the daemon's authoritative rule; unknown or unavailable history status must not permanently lock a session in the sidebar. This local UI gate is **not an atomic cross-client lock**: another client can start work after this host's check, and the daemon still provides the final Running/Cancelling rejection. No shared daemon lifecycle behavior is changed here.
- Metadata events are handled before active-session filtering/loading. List request generations reject stale snapshots; deletion tombstones reject old history/open/list/import results and prevent resurrection. Only the deleted session's draft is removed; deleting the active session invalidates its requests/stream/interactions, switches to an available session, or leaves an empty state permitting creation. Text drafts are preserved per session. Existing owned-file/uncertain-delivery cleanup policy is unchanged.
- Focused local WebSocket and real Win32 button/dialog tests use injected modal drivers and never write the real clipboard. These host-toolchain checks are not physical Windows 7 acceptance.

## Native attachments

- Paste into the chat EDIT through the right-click menu, Ctrl+V or Shift+Insert. All three send one attachment-aware `WM_PASTE`. Unicode `CF_HDROP` file batches take priority over images; registered `PNG`, `CF_DIBV5`, `CF_DIB` and legacy `CF_BITMAP` images are decoded/normalized to PNG using GDI+ v1. `CF_BITMAP` is snapshotted through `GetObjectW`/`GetDIBits` into the same bounded DIB pipeline, covering older Office and screenshot tools that do not publish DIB or PNG. Plain text continues through the native EDIT handler. Unsupported/invalid attachment formats fail explicitly rather than silently pasting a partial batch.
- When the attachment list has exactly one item, Preview works without selecting the row. With multiple items, select the file to preview; Copy and Remove still require a selection.
- Open **附件管理** for a separate non-modal draft/history/queue list. Add multiple files, remove draft entries, preview supported types, copy an actual file (`CF_HDROP`), or copy an actual image (`PNG` plus `CF_DIBV5` with explicit RGBA masks, BI_BITFIELDS and sRGB). Both image formats preserve transparency. Copy is not text containing a path. Previews never execute HTML or arbitrary attachments; PDF preview explicitly invokes the installed associated viewer.
- Empty text with attachments is permitted. The local daemon receives `message.attachments: string[]`; message/history/queue attachment objects retain `path`, `name` and optional `mimeType`. There is no remote upload RPC or remote-path support.
- Drafts belong to sessions. Successful and queued receipts remove only the sent draft IDs; errors retain them, and attachments added during a send are preserved. Background paste/import jobs retain the original session. File validation is all-or-nothing, includes readability, rejects directories/missing files and preserves Unicode/long paths without truncation. File-picker buffer overflow fails the entire selection rather than truncating it.
- Pending attachment work is counted per session, including paste events still queued for the timer and background preparation results awaiting delivery. Both the Send button and command handler gate on the same count. Sending must be retried after preparation; it never consumes or clears input while waiting. RAII tickets release counts on errors and dropped channels.
- Clipboard handles remain system-owned: data is copied before closing the clipboard; no `GlobalFree` or `DragFinish` is applied to source handles. Snapshot memory copies remain on the UI thread while holding an owner-opened clipboard. Before allocation/locking, each GlobalSize is checked against a **256 MiB aggregate snapshot byte budget**, including all image candidates. Oversized/empty data is explicitly rejected without truncation. This bounds copying but is not a latency guarantee: delayed-rendering clipboard owners can still block Windows API calls. Image pixel export is also capped at 256 MiB. Disk I/O, validation and image conversion run on background workers.
- Add files uses the traditional modal Win32 selector on the UI thread with the main HWND as owner, a single-open guard and reentrant state-dispatch protection. Modal native message handling is intentional, not background heavy I/O. Only selected-file validation runs in a worker; no ownerless blocking picker can outlive the window and hold runtime shutdown open.
- Async copy records the clipboard sequence and a monotonically increasing copy generation when requested. Publishing checks both again while holding the clipboard, immediately before EmptyClipboard. If the user copied elsewhere or a newer copy was requested, the old result is explicitly cancelled without replacing clipboard contents.
- Pasted PNGs are privately owned files under `%LOCALAPPDATA%\\miniQ-win7\\attachments` (or the configured isolated data directory). Removing an unsent draft, failed preparation, or dropping its result receiver deletes only generated files. Once dispatched, timeout/disconnect/error is uncertain delivery: retain the generated source even after removing the draft or closing the app. A successful/queued daemon receipt permits cleanup only when it contains a complete, corresponding absolute attachment path different from the local source; absent/same paths retain it. User-selected source files are never deleted. Retained uncertain files have no automatic garbage collection. Nothing is sent or opened automatically. User paste is not agent screen capture; platform automation capabilities are unchanged.
- Image snapshots preserve PNG, DIBV5, DIB and `CF_BITMAP` candidates in preference order, choosing the first successfully decoded format, not merely the first advertised one. A corrupt PNG or unsupported ICC-bearing V5 can therefore negotiate an ordinary valid DIB or the final bitmap snapshot. DIB support accepts uncompressed RGB and 16/32-bit bitfields with BITMAPINFOHEADER/V4/V5 headers; compressed DIB, external color profiles and ANSI DROPFILES are rejected when no usable candidate exists. All candidate decoding errors are reported if none succeeds. Transcript NUL characters display as visible `\\0` escapes so native SetWindowText cannot truncate subsequent content or attachments. Formats are not silently truncated; actual preview/EDIT and system runtime limits still apply.
- Focused host tests cover format bounds, Chinese/multiple/long file paths, all-or-nothing validation, draft lifecycle, actual local WebSocket attachment-only send/queued/error contracts, native EDIT message injection, history/queue copy/preview dispatch, GDI+ PNG/DIB roundtrips and native `HBITMAP` snapshot conversion. Normal tests do not overwrite the user's clipboard. The real Win32 clipboard roundtrip tests are **ignored by default** and require an explicitly disposable desktop and serial execution (`attachment_real_win32_clipboard`, `--ignored --test-threads=1`); arbitrary delayed-rendered user formats cannot be restored losslessly. Native Windows 7 SP1 hardware/runtime acceptance remains outstanding.

## Development checks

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
- Chat uses a lightweight custom-drawn GDI+ Markdown canvas (bubbles, headings, lists, quotes, dark code cards, attachment chips) rather than a full browser/HTML renderer; inline rich-text selection inside individual words is replaced by one-click message/code-block copy and `Ctrl+C` full-transcript copy. Settings use a fixed-size themed form; dynamic per-monitor DPI changes are not implemented.
- Screenshot and input helpers are not RPC-integrated, and toast notifications are not provided.
- No signed automatic update flow exists. Update helpers only describe a manifest/staging path, verify SHA-256, and launch a local installer; SHA-256 is an integrity hash, **not a digital signature** or publisher authentication. No integrated download/verification/automatic-upgrade UI is provided.
- Win7 target compilation, physical-device testing, graphics/input permissions, daemon/dependency compatibility, and installer acceptance remain unverified. No Win7 acceptance suite is claimed to have passed.

The daemon host uses `MINIQ_WIN7_DAEMON_PATH` or a bundled `miniq-daemon.exe` next to the host executable. `--check-runtime` checks the daemon binary's availability; it is not a Win7 compatibility certification.
