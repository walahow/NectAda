#Requires -RunAsAdministrator
<#
.SYNOPSIS
    Securely installs and registers NectAda's Windows 11 Virtual Camera COM DLL
    in an Administrator-owned directory (`C:\Program Files\NectAda\nectada_vcam.dll`)
    so standard users cannot replace the DLL loaded by FrameServer (LOCAL SERVICE).
#>
param(
    [string]$SourceDll = (Join-Path $PSScriptRoot "..\target\release\nectada_vcam.dll")
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $SourceDll)) {
    throw "Source DLL not found: $SourceDll. Build first with: cargo build --release -p nectada-vcam"
}

$InstallDir = "C:\Program Files\NectAda"
$TargetDll  = Join-Path $InstallDir "nectada_vcam.dll"
$LegacyDll  = "C:\ProgramData\NectAda\nectada_vcam.dll"

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

# Lock directory permissions: SYSTEM + Administrators = Full, LOCAL SERVICE + Users = Read & Execute only
icacls $InstallDir /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" "NT AUTHORITY\LOCAL SERVICE:(OI)(CI)RX" "BUILTIN\Users:(OI)(CI)RX" | Out-Null

Copy-Item -Path $SourceDll -Destination $TargetDll -Force
icacls $TargetDll /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:F" "BUILTIN\Administrators:F" "NT AUTHORITY\LOCAL SERVICE:RX" "BUILTIN\Users:RX" | Out-Null

# Register HKLM COM CLSID pointing to the protected Program Files DLL
$proc = Start-Process -FilePath "regsvr32.exe" -ArgumentList "/s", "`"$TargetDll`"" -Wait -PassThru
if ($proc.ExitCode -ne 0) {
    throw "regsvr32 failed with exit code $($proc.ExitCode)"
}

# Remove legacy user-writable DLL from ProgramData if present
if (Test-Path $LegacyDll) {
    Remove-Item -Path $LegacyDll -Force -ErrorAction SilentlyContinue
}

Write-Host "[OK] Registered hardened NectAda Virtual Camera at $TargetDll" -ForegroundColor Green
icacls $TargetDll
