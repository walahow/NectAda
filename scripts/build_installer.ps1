<#
.SYNOPSIS
    Builds NectAda's All-in-One Windows 11 NSIS installer (`NectAda-Setup-x64-v<version>.exe`).
    Expects `nectada-desktop.exe` and `nectada_vcam.dll` in `target/release/` (or pass `-Build`
    to compile the frontend + Rust release binaries automatically).
#>
param(
    [string]$Version = "",
    [switch]$Build,
    [string]$OutDir = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")

if ([string]::IsNullOrWhiteSpace($Version)) {
    $tauriConf = Get-Content (Join-Path $RepoRoot "apps\desktop\src-tauri\tauri.conf.json") -Raw | ConvertFrom-Json
    $Version = $tauriConf.version
}
$CleanVersion = $Version.TrimStart("v", "V")

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $RepoRoot "target\installer"
}

if ($Build) {
    Write-Host "[1/3] Building desktop frontend..." -ForegroundColor Cyan
    Push-Location (Join-Path $RepoRoot "apps\desktop")
    try {
        npm run build
        if ($LASTEXITCODE -ne 0) { throw "Frontend build failed" }
    } finally {
        Pop-Location
    }

    Write-Host "[2/3] Building Rust release binaries (nectada-desktop + nectada-vcam)..." -ForegroundColor Cyan
    Push-Location $RepoRoot
    try {
        cargo build --release -p nectada-desktop --features custom-protocol -p nectada-vcam
        if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed" }
    } finally {
        Pop-Location
    }
}

$DesktopExe = Join-Path $RepoRoot "target\release\nectada-desktop.exe"
$VcamDll    = Join-Path $RepoRoot "target\release\nectada_vcam.dll"
$IconIco    = Join-Path $RepoRoot "apps\desktop\src-tauri\icons\icon.ico"
$GuardInst  = Join-Path $RepoRoot "scripts\install_tether_guard_admin.ps1"
$GuardUnin  = Join-Path $RepoRoot "scripts\uninstall_tether_guard_admin.ps1"
$NsiScript  = Join-Path $RepoRoot "installer\NectAda.nsi"

foreach ($req in @($DesktopExe, $VcamDll, $IconIco, $GuardInst, $GuardUnin, $NsiScript)) {
    if (-not (Test-Path $req)) {
        throw "Required file missing: $req. Run with -Build or build release targets first."
    }
}

$MakeNsis = @(
    (Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
    "C:\Program Files (x86)\NSIS\makensis.exe",
    "C:\Program Files\NSIS\makensis.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

if (-not $MakeNsis) {
    throw "NSIS (makensis.exe) not found. Install via: winget install --id NSIS.NSIS -e"
}

$StageDir = Join-Path $RepoRoot "target\installer-stage"
if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

Copy-Item $DesktopExe (Join-Path $StageDir "NectAda.exe") -Force
Copy-Item $VcamDll    (Join-Path $StageDir "nectada_vcam.dll") -Force
Copy-Item $IconIco    (Join-Path $StageDir "icon.ico") -Force
Copy-Item $GuardInst  (Join-Path $StageDir "install_tether_guard_admin.ps1") -Force
Copy-Item $GuardUnin  (Join-Path $StageDir "uninstall_tether_guard_admin.ps1") -Force

$OutExe = Join-Path $OutDir "NectAda-Setup-x64-v$CleanVersion.exe"
Write-Host "[3/3] Compiling NSIS installer -> $OutExe" -ForegroundColor Cyan

& $MakeNsis "/V3" "/DAPP_VERSION=$CleanVersion" "/DSTAGE_DIR=$StageDir" "/DOUT_FILE=$OutExe" $NsiScript
if ($LASTEXITCODE -ne 0) {
    throw "makensis failed with exit code $LASTEXITCODE"
}

$Info = Get-Item $OutExe
$Hash = (Get-FileHash -Algorithm SHA256 $OutExe).Hash
Write-Host ("[OK] Built {0} ({1:N2} MB)" -f $Info.FullName, ($Info.Length / 1MB)) -ForegroundColor Green
Write-Host "SHA-256: $Hash" -ForegroundColor DarkGray
