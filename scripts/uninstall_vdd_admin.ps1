#Requires -RunAsAdministrator
<#
.SYNOPSIS
    Cleanly uninstalls the Parsec Virtual Display Driver (Parsec VDD), removes any residual
    PnP display adapter devices and Driver Store packages, cleans custom VDD registry modes,
    and removes NectAda's VDD staging directory.
#>

$ErrorActionPreference = "Stop"

$StageDir = "C:\Program Files\NectAda\vdd"
$RegVdd   = "HKLM:\SOFTWARE\Parsec\vdd"
$RegRoot  = "HKLM:\SOFTWARE\Parsec"

# 1. Run Parsec VDD's built-in silent uninstaller if present
$uninstallCandidates = @(
    "C:\Program Files\Parsec\vdd\Uninstall.exe",
    "C:\Program Files (x86)\Parsec\vdd\Uninstall.exe"
)

$uninstallRegRoots = @(
    "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"
)
foreach ($root in $uninstallRegRoots) {
    $entries = Get-ItemProperty -Path $root -ErrorAction SilentlyContinue |
        Where-Object {
            ($_.DisplayName -like "*Parsec Virtual Display*") -or
            ($_.PSChildName -like "*Parsec*VDD*") -or
            ($_.UninstallString -like "*Parsec\vdd*")
        }
    foreach ($entry in $entries) {
        if ($entry.UninstallString) {
            $raw = ([string]$entry.UninstallString).Trim()
            if ($raw.StartsWith('"')) {
                $endQuote = $raw.IndexOf('"', 1)
                if ($endQuote -gt 1) {
                    $uninstallCandidates += $raw.Substring(1, $endQuote - 1)
                }
            } else {
                $uninstallCandidates += ($raw -split '\s+')[0]
            }
        }
    }
}

$ranUninstaller = $false
foreach ($uninst in ($uninstallCandidates | Select-Object -Unique)) {
    if (-not [string]::IsNullOrWhiteSpace($uninst) -and (Test-Path $uninst)) {
        Write-Host "[INFO] Running Parsec VDD uninstaller: $uninst /S" -ForegroundColor Cyan
        $proc = Start-Process -FilePath $uninst -ArgumentList "/S" -Wait -PassThru
        Write-Host "[OK] Uninstaller exited with code $($proc.ExitCode)" -ForegroundColor Green
        $ranUninstaller = $true
        Start-Sleep -Seconds 1
    }
}
if (-not $ranUninstaller) {
    Write-Host "[INFO] Built-in Parsec VDD uninstaller not found; continuing with PnP cleanup" -ForegroundColor Yellow
}

# 2. Remove any remaining Parsec VDD / mmidd PnP devices via pnputil
$remDevices = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue |
    Where-Object {
        ($_.FriendlyName -like "*Parsec Virtual Display*") -or
        ($_.Name -like "*Parsec Virtual Display*") -or
        ($_.InstanceId -like "ROOT\DISPLAY\*") -and (
            ($_.FriendlyName -like "*Parsec*") -or ($_.InstanceId -like "*MMIDD*")
        )
    }

foreach ($dev in $remDevices) {
    Write-Host "[INFO] Removing PnP device $($dev.FriendlyName) ($($dev.InstanceId))..." -ForegroundColor Cyan
    & pnputil.exe /remove-device $dev.InstanceId | Out-Host
}

# Remove Parsec VDD driver package(s) from Windows Driver Store
$enumOut = (& pnputil.exe /enum-drivers 2>$null) -join "`n"
if (-not [string]::IsNullOrWhiteSpace($enumOut)) {
    $blocks = $enumOut -split "(\r?\n){2,}"
    foreach ($block in $blocks) {
        if ($block -match "(?i)mmidd\.inf" -or ($block -match "(?i)Parsec" -and $block -match "(?i)Display")) {
            if ($block -match "(?i)Published Name\s*:\s*(oem\d+\.inf)") {
                $oemInf = $Matches[1]
                Write-Host "[INFO] Deleting driver package $oemInf from Driver Store..." -ForegroundColor Cyan
                & pnputil.exe /delete-driver $oemInf /uninstall /force | Out-Host
            }
        }
    }
}

# 3. Clean up HKLM:\SOFTWARE\Parsec\vdd and NectAda VDD staging files
if (Test-Path $RegVdd) {
    Remove-Item -Path $RegVdd -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "[OK] Removed registry key $RegVdd" -ForegroundColor Green
}
if (Test-Path $RegRoot) {
    $subkeys = @(Get-ChildItem -Path $RegRoot -ErrorAction SilentlyContinue)
    $props = (Get-Item -Path $RegRoot -ErrorAction SilentlyContinue).Property
    if ($subkeys.Count -eq 0 -and (-not $props -or $props.Count -eq 0)) {
        Remove-Item -Path $RegRoot -Force -ErrorAction SilentlyContinue
        Write-Host "[OK] Removed empty registry key $RegRoot" -ForegroundColor Green
    }
}

if (Test-Path $StageDir) {
    Remove-Item -Path $StageDir -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "[OK] Removed staging directory $StageDir" -ForegroundColor Green
}

# 4. Verify removal
$leftover = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue |
    Where-Object {
        ($_.FriendlyName -like "*Parsec Virtual Display*") -or
        ($_.Name -like "*Parsec Virtual Display*")
    }
if ($leftover) {
    Write-Host "[WARN] Parsec Virtual Display Adapter still listed (a reboot may be required to finish driver unload)." -ForegroundColor Yellow
} else {
    Write-Host "[OK] Parsec Virtual Display Driver cleanly removed." -ForegroundColor Green
}
