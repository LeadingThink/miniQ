param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release",
    [string]$Target = "x86_64-win7-windows-msvc",
    [string]$InnoSetup = "ISCC.exe"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Repo = Resolve-Path (Join-Path $Root "..\..")
$HostTargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "target" }
$RepoTargetDir = Join-Path $Repo "target"
$HostBinaryDir = Join-Path (Join-Path $HostTargetDir $Target) $Profile
$DaemonBinaryDir = Join-Path (Join-Path $RepoTargetDir $Target) $Profile
$ReleaseDir = Join-Path $Root "release"

if (-not (Test-Path (Join-Path $Root "Cargo.toml"))) {
    throw "Win7 Cargo project not found: $Root"
}

Push-Location $Root
try {
    cargo build --target $Target --profile $Profile
    Push-Location $Repo
    try {
        cargo build --package miniq-daemon --target $Target --profile $Profile
    } finally {
        Pop-Location
    }
    New-Item -ItemType Directory -Force $ReleaseDir | Out-Null
    Copy-Item (Join-Path $HostBinaryDir "miniq-desktop-win7.exe") $ReleaseDir -Force
    Copy-Item (Join-Path $DaemonBinaryDir "miniq-daemon.exe") $ReleaseDir -Force
    & $InnoSetup (Join-Path $PSScriptRoot "miniq-win7.iss")
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}