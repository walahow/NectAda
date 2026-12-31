#Requires -RunAsAdministrator
<#
.SYNOPSIS
    Installs the official WHQL-signed Parsec Virtual Display Driver (Parsec VDD) for NectAda's
    USB Extended Display mode and configures phone-friendly 16:9 and 20:9 display resolutions.
    Never modifies bcdedit or Windows Test Signing Mode.
#>

param(
    [string]$DriverPackagePath = ""
)

$ErrorActionPreference = "Stop"

$InstallRoot = "C:\Program Files\NectAda"
$StageDir    = Join-Path $InstallRoot "vdd"
$DownloadUrl = "https://builds.parsec.app/vdd/parsec-vdd-0.45.0.0.exe"
$InstallerExe = Join-Path $StageDir "parsec-vdd-0.45.0.0.exe"

New-Item -ItemType Directory -Path $InstallRoot -Force | Out-Null
# Preserve LOCAL SERVICE RX on C:\Program Files\NectAda for nectada_vcam.dll
icacls $InstallRoot /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" "NT AUTHORITY\LOCAL SERVICE:(OI)(CI)RX" "BUILTIN\Users:(OI)(CI)RX" | Out-Null

New-Item -ItemType Directory -Path $StageDir -Force | Out-Null
icacls $StageDir /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" "BUILTIN\Users:(OI)(CI)RX" | Out-Null

if (-not [string]::IsNullOrWhiteSpace($DriverPackagePath)) {
    if (-not (Test-Path $DriverPackagePath)) {
        throw "Specified -DriverPackagePath does not exist: $DriverPackagePath"
    }
    $resolvedPkg = (Resolve-Path $DriverPackagePath).Path
    $ext = [System.IO.Path]::GetExtension($resolvedPkg).ToLowerInvariant()
    if ($ext -eq ".exe") {
        Copy-Item -Path $resolvedPkg -Destination $InstallerExe -Force
    } elseif ($ext -eq ".inf") {
        Write-Host "[INFO] Installing Parsec VDD INF via pnputil: $resolvedPkg" -ForegroundColor Cyan
        & pnputil.exe /add-driver $resolvedPkg /install | Out-Host
        if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 259) {
            throw "pnputil /add-driver failed with exit code $LASTEXITCODE"
        }
        $InstallerExe = ""
    } else {
        throw "Unsupported -DriverPackagePath extension '$ext' (expected .exe or .inf)"
    }
} else {
    Write-Host "[INFO] Downloading official WHQL-signed Parsec VDD installer..." -ForegroundColor Cyan
    [System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $DownloadUrl -OutFile $InstallerExe -UseBasicParsing
}

if (-not [string]::IsNullOrWhiteSpace($InstallerExe) -and (Test-Path $InstallerExe)) {
    icacls $InstallerExe /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:F" "BUILTIN\Administrators:F" "BUILTIN\Users:RX" | Out-Null
    Write-Host "[INFO] Running Parsec VDD silent installer..." -ForegroundColor Cyan
    $proc = Start-Process -FilePath $InstallerExe -ArgumentList "/S" -Wait -PassThru
    if ($proc.ExitCode -ne 0) {
        throw "Parsec VDD silent installer exited with code $($proc.ExitCode)"
    }
}

# Register custom phone-friendly 16:9 and 20:9 display modes in HKLM:\SOFTWARE\Parsec\vdd (slots 0..4)
$RegBase = "HKLM:\SOFTWARE\Parsec\vdd"
New-Item -Path $RegBase -Force | Out-Null

$CustomModes = @(
    @{ Slot = "0"; Width = 1920; Height = 1080; Hz = 60 },
    @{ Slot = "1"; Width = 1280; Height = 720;  Hz = 60 },
    @{ Slot = "2"; Width = 2160; Height = 1080; Hz = 60 },
    @{ Slot = "3"; Width = 1600; Height = 720;  Hz = 60 },
    @{ Slot = "4"; Width = 2400; Height = 1080; Hz = 60 }
)

foreach ($mode in $CustomModes) {
    $slotKey = Join-Path $RegBase $mode.Slot
    New-Item -Path $slotKey -Force | Out-Null
    New-ItemProperty -Path $slotKey -Name "width"  -Value ([int]$mode.Width)  -PropertyType DWord -Force | Out-Null
    New-ItemProperty -Path $slotKey -Name "height" -Value ([int]$mode.Height) -PropertyType DWord -Force | Out-Null
    New-ItemProperty -Path $slotKey -Name "hz"     -Value ([int]$mode.Hz)     -PropertyType DWord -Force | Out-Null
}
Write-Host "[OK] Configured 5 custom phone display modes in $RegBase" -ForegroundColor Green

# Verify Parsec Virtual Display Adapter is present and OK in Device Manager
$vddDevice = $null
for ($attempt = 0; $attempt -lt 20; $attempt++) {
    $vddDevice = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue |
        Where-Object {
            ($_.FriendlyName -like "*Parsec Virtual Display*") -or
            ($_.Name -like "*Parsec Virtual Display*") -or
            ($_.InstanceId -like "*MMIDD*")
        } |
        Select-Object -First 1
    if ($vddDevice -and $vddDevice.Status -eq "OK") {
        break
    }
    Start-Sleep -Milliseconds 500
}

if (-not $vddDevice -or $vddDevice.Status -ne "OK") {
    $statusDesc = if ($vddDevice) { "$($vddDevice.FriendlyName) ($($vddDevice.Status))" } else { "not found" }
    throw "Parsec Virtual Display Adapter verification failed: $statusDesc"
}

Write-Host "[OK] Verified Parsec Virtual Display Adapter: $($vddDevice.FriendlyName) [Status=$($vddDevice.Status)]" -ForegroundColor Green
