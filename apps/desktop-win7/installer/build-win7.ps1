param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release",
    [string]$Toolchain = "nightly-2026-11-29",
    [ValidateSet("x86_64-win7-windows-msvc")]
    [string]$Target = "x86_64-win7-windows-msvc",
    [string]$InnoSetup = "ISCC.exe"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Repo = (Resolve-Path (Join-Path $Root "..\..")).Path
$HostTargetDir = Join-Path $Root "target"
$DaemonTargetDir = Join-Path $Repo "target"
$HostBinaryDir = Join-Path (Join-Path $HostTargetDir $Target) $Profile
$DaemonBinaryDir = Join-Path (Join-Path $DaemonTargetDir $Target) $Profile
$ReleaseDir = Join-Path $Root "release"
$CargoProfile = if ($Profile -eq "debug") { "dev" } else { "release" }
$BuildArgs = @("+$Toolchain", "build", "--locked", "-Z", "build-std", "--target", $Target, "--profile", $CargoProfile)

# Keep the CRT policy local to this Win7 build, including bundled C dependencies.
$FlagsName = "CARGO_TARGET_X86_64_WIN7_WINDOWS_MSVC_RUSTFLAGS"
$PreviousFlags = [Environment]::GetEnvironmentVariable($FlagsName, "Process")
try {
    [Environment]::SetEnvironmentVariable($FlagsName, "-C target-feature=+crt-static", "Process")
    if ($env:RUSTFLAGS -or $env:CARGO_ENCODED_RUSTFLAGS) {
        throw "Clear RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS before building: they override the Win7 static CRT policy."
    }
    & cargo @BuildArgs --manifest-path (Join-Path $Root "Cargo.toml") --target-dir $HostTargetDir
    if ($LASTEXITCODE -ne 0) { throw "Win7 client build failed: $LASTEXITCODE" }

    # Native UI supplies capture/input; do not enable modern daemon desktop APIs.
    & cargo @BuildArgs --manifest-path (Join-Path $Repo "Cargo.toml") --target-dir $DaemonTargetDir --package miniq-daemon --no-default-features
    if ($LASTEXITCODE -ne 0) { throw "Win7 daemon build failed: $LASTEXITCODE" }
} finally {
    [Environment]::SetEnvironmentVariable($FlagsName, $PreviousFlags, "Process")
}

& node (Join-Path $PSScriptRoot "check-pe-runtime.mjs") (Join-Path $HostBinaryDir "miniq-desktop-win7.exe") (Join-Path $DaemonBinaryDir "miniq-daemon.exe")
if ($LASTEXITCODE -ne 0) { throw "Win7 binaries depend on an external CRT or have an invalid PE image" }

New-Item -ItemType Directory -Force $ReleaseDir | Out-Null
Copy-Item (Join-Path $HostBinaryDir "miniq-desktop-win7.exe") $ReleaseDir -Force
Copy-Item (Join-Path $DaemonBinaryDir "miniq-daemon.exe") $ReleaseDir -Force
& $InnoSetup (Join-Path $PSScriptRoot "miniq-win7.iss")
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
