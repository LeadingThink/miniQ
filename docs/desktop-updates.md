# Desktop updates

miniQ uses the Tauri 2 updater with signed artifacts hosted on Qiniu at
`https://oss.zaiwen.top/releases/miniq/`. The public `LeadingThink/miniQ-releases`
repository remains a mirror and emergency fallback. Source code can remain
private while installed clients fetch releases without embedded credentials.

## Client behavior

- Packaged builds check for updates ten seconds after startup and every ten minutes.
- Development builds never contact the update endpoint.
- An available version appears in the sidebar.
- Clicking the update downloads and verifies the complete package before stopping the daemon.
- The authenticated, local-only `daemon.shutdownIfIdle` RPC refuses an update while
  main turns, child agents, queued messages or admitted requests remain. A shared
  admission gate blocks new work atomically once the idle check succeeds. Refusal
  leaves tasks and queues untouched and restores the desktop connection.
- `daemon.shutdown` is an explicit cancelling shutdown command, never an updater
  fallback. Older daemons without idle shutdown must be closed when idle before
  manual installation; an unknown method must not trigger cancelling shutdown.
- The desktop waits for the daemon port to close, installs the package, and relaunches.

The first updater-enabled build must still be installed manually. Every later
version can update from the signed release feed.

Releases use the workflow below so artifacts and metadata are generated together.
Do not bypass it with manually uploaded installers or updater manifests.

## FFmpeg mirror

The daemon reuses installed FFmpeg and FFprobe binaries. For missing tools it
tries `https://oss.zaiwen.top/releases/miniq/ffmpeg-static/b6.1.1/` first and
the corresponding `eugeneware/ffmpeg-static` GitHub release second. Each archive
must match the SHA-256 pinned in `media_binaries.rs`. `MINIQ_FFMPEG_BASE_URL`
selects a single custom source; `MINIQ_DISABLE_AUTO_FFMPEG=1` disables downloads.

To sync a new version, update the client URLs and archive hashes plus the version
and notice hashes in `upload_qiniu_ffmpeg.py`. Run `gh workflow run publish-backgrounds.yml
--ref <branch> -f asset=ffmpeg` before shipping the client. This copies the
archives, licenses and build notes, then verifies each public URL. Add
`-f verify_only=true` to check the public files without uploading.

## Signing secrets

The private source repository must define:

- `TAURI_SIGNING_PRIVATE_KEY`
- `RELEASES_TOKEN`

`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` is only needed when the configured private
key was generated with a password.

`RELEASES_TOKEN` must be a fine-grained token limited to the
`LeadingThink/miniQ-releases` repository with read/write access to Contents.
The repository also requires `QINIU_ACCESS_KEY`, `QINIU_SECRET_KEY`, and
`QINIU_BUCKET` secrets. Limit that Qiniu key to release-object upload and CDN
refresh permissions for the production bucket.
Do not use a broad personal access token. The updater public key is committed in
`apps/desktop/src-tauri/tauri.conf.json`; the private key must never be committed.

Formal macOS releases also require an active Apple Developer Program team and:

- `APPLE_CERTIFICATE`: base64-encoded Developer ID Application certificate (`.p12`)
- `APPLE_CERTIFICATE_PASSWORD`
- `APPLE_SIGNING_IDENTITY`
- `APPLE_ID`
- `APPLE_PASSWORD`: an app-specific password, not the Apple ID password
- `APPLE_TEAM_ID`

When these Apple values are incomplete, the current workflow explicitly warns
and publishes an unsigned, unnotarized macOS build with installation guidance.
Before calling a macOS release signed, verify the build's Developer ID signing,
notarization and stapling results; the existence of secret names alone is not
proof. Ad-hoc code identity can change after upgrades and invalidate prior macOS
Accessibility or Screen Recording grants. Updater signatures do not solve this.
The same Apple Developer Program team can sign the 在问 iOS App.

## Publishing

1. Update the version in the root workspace, desktop Cargo manifest,
   `apps/desktop/package.json`, and `apps/desktop/src-tauri/tauri.conf.json`.
2. Run `npm run release:check-version -- vX.Y.Z` in `apps/desktop`.
3. Commit, create and push the `vX.Y.Z` source tag.
4. Run the `Release Desktop Update` workflow with that tag.

The workflow builds matching daemon sidecars and signed updater artifacts for
Windows x64, macOS Apple Silicon, macOS Intel, and Linux x64. It publishes NSIS,
DMG, AppImage, and deb installers, then creates one `latest.json` containing all
four updater targets. Versioned assets are uploaded to Qiniu first, followed by
the stable update manifest and a CDN refresh; GitHub Releases receives the same
files plus its own GitHub-addressed `latest.json` as a functional fallback. A
release is published only after every target succeeds.
Starting with v0.1.54, the same workflow publishes prebuilt terminal packages,
`terminal.json` (version, target URLs and SHA-256 hashes), `install.sh`, and
`install.ps1`. Versioned assets are uploaded before these three stable files at
`https://oss.zaiwen.top/releases/miniq/`. The stable terminal manifest must cover
every requested platform; do not publish a desktop release with a missing matching
CLI/daemon pair. The Unix and Windows installer tests run in release validation.
`miniq update` and the desktop terminal-install action embed these reviewed
installers. Upgrades activate an immutable version directory with one version
pointer; they never stop a daemon or change the user's conversation database.
The workflow also updates `https://miniq.zaiwenai.com/latest.json` in the legacy
`miniq-zaiwenai` bucket so already-installed clients continue receiving updates.

After uploading the installers, the desktop publisher updates the desktop entries
in `https://oss.zaiwen.top/releases/manifest.json`, the Zaiwen download page's OSS
source. URLs, byte sizes and SHA-256 values come from the built installers. Existing
mobile entries, other products and installation guidance are preserved. Missing
installers, a version downgrade or a concurrent shared-manifest edit stops
publication instead of replacing valid download metadata. Desktop and Android
publication jobs share a concurrency group; the publisher also refreshes the
download-page manifest in the CDN.

The deployed Zaiwen download page currently tries its same-origin
`/downloads/releases.json` before the OSS source. This is a static file, so
updating Qiniu alone does not update the page's preferred manifest. After the
workflow succeeds, merge the newly published miniQ desktop entries into the
same-origin manifest while preserving other products and mobile entries. Keep
the Zaiwen repository's `web/public/downloads/releases.json` and
`FALLBACK_MANIFEST` in `web/src/views/download/release-manifest.ts` aligned, so a
later site deployment cannot restore old installer links. Deploy the public
manifest atomically under the website's existing release lock, retaining a
recoverable copy. Verify both public manifest URLs and their installer versions,
sizes and hashes before reporting the download page updated; a full website
rebuild or restart is unnecessary for the static manifest.

Linux desktop builds use Ubuntu 24.04. The screen capture dependency requires
newer PipeWire headers than Ubuntu 22.04 provides. The build installs the system
development dependencies documented by XCap, including PipeWire, Wayland, EGL,
XCB and libclang. Linux installers target Ubuntu 24.04 or a compatible newer
distribution; this requirement must accompany the download-page instructions.

Tauri update signatures protect package integrity. Windows Authenticode signing
is a separate requirement and should be added before broad public distribution
to reduce SmartScreen warnings.
