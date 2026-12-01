param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release",
    [string]$Toolchain = "nightly-2026-11-29",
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

& cargo @BuildArgs --manifest-path (Join-Path $Root "Cargo.toml") --target-dir $HostTargetDir
if ($LASTEXITCODE -ne 0) { throw "Win7 client build failed: $LASTEXITCODE" }

# The legacy host supplies its own native UI and does not use modern desktop capture/input APIs.
& cargo @BuildArgs --manifest-path (Join-Path $Repo "Cargo.toml") --target-dir $DaemonTargetDir --package miniq-daemon --no-default-features
if ($LASTEXITCODE -ne 0) { throw "Win7 daemon build failed: $LASTEXITCODE" }

New-Item -ItemType Directory -Force $ReleaseDir | Out-Null
Copy-Item (Join-Path $HostBinaryDir "miniq-desktop-win7.exe") $ReleaseDir -Force
Copy-Item (Join-Path $DaemonBinaryDir "miniq-daemon.exe") $ReleaseDir -Force
& $InnoSetup (Join-Path $PSScriptRoot "miniq-win7.iss")
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
