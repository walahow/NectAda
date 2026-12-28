#Requires -RunAsAdministrator
<#
.SYNOPSIS
    Cleanly removes NectAda's Windows Local-Only USB Tethering Guard Scheduled Task,
    guard script, pause flag, and restores AutomaticMetric on any active Android USB
    Tethering adapters.
#>

$ErrorActionPreference = "Stop"

$TargetScript = "C:\Program Files\NectAda\nectada_tether_guard.ps1"
$PauseFlag    = "C:\ProgramData\NectAda\tether_guard_paused.flag"
$TaskPath     = "\NectAda\"
$TaskName     = "UsbTetherLocalOnlyGuard"

$existingTask = Get-ScheduledTask -TaskPath $TaskPath -TaskName $TaskName -ErrorAction SilentlyContinue
if ($existingTask) {
    Unregister-ScheduledTask -TaskPath $TaskPath -TaskName $TaskName -Confirm:$false
    Write-Host "[OK] Unregistered Scheduled Task $TaskPath$TaskName" -ForegroundColor Green
} else {
    Write-Host "[INFO] Scheduled Task $TaskPath$TaskName not found (already removed)" -ForegroundColor Yellow
}

if (Test-Path $TargetScript) {
    Remove-Item -Path $TargetScript -Force
    Write-Host "[OK] Removed $TargetScript" -ForegroundColor Green
}

if (Test-Path $PauseFlag) {
    Remove-Item -Path $PauseFlag -Force -ErrorAction SilentlyContinue
    Write-Host "[OK] Removed $PauseFlag" -ForegroundColor Green
}

function Test-IsExcludedAdapterDescription {
    param([string]$Description)
    if ([string]::IsNullOrWhiteSpace($Description)) {
        return $false
    }
    $d = $Description.ToLowerInvariant()
    $excluded = @(
        "wi-fi", "wifi", "wireless", "realtek", "intel", "asix",
        "tp-link", "tplink", "virtual", "hyper-v", "wsl", "vmware",
        "tailscale", "wireguard", "zerotier", "bluetooth", "loopback",
        "tap-windows", "wintun", "nordlynx", "openvpn", "vbox"
    )
    foreach ($bad in $excluded) {
        if ($d.Contains($bad)) {
            return $true
        }
    }
    return $false
}

function Test-IsAndroidUsbTetherDescription {
    param([string]$Description)
    if ([string]::IsNullOrWhiteSpace($Description) -or (Test-IsExcludedAdapterDescription $Description)) {
        return $false
    }
    $d = $Description.ToLowerInvariant()

    if ($d.Contains("remote ndis") -or $d.Contains("usbncm") -or $d.Contains("usb ncm") -or $d.Contains("cdc ncm")) {
        return $true
    }
    if ($d.Contains("android") -and $d.Contains("rndis")) {
        return $true
    }
    if ($d.Contains("rndis") -and ($d.Contains("usb") -or $d.Contains("sharing"))) {
        return $true
    }
    return $false
}

function Test-IsAndroidUsbTetherAdapter {
    param($Adapter)
    $desc = [string]$Adapter.InterfaceDescription
    if (Test-IsAndroidUsbTetherDescription $desc) {
        return $true
    }
    if (Test-IsExcludedAdapterDescription $desc) {
        return $false
    }
    $guid = [string]$Adapter.InterfaceGuid
    if ([string]::IsNullOrWhiteSpace($guid)) {
        return $false
    }

    $classRoot = "HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}"
    $entry = Get-ChildItem -Path $classRoot -ErrorAction SilentlyContinue |
        Where-Object { $_.PSChildName -match '^\d+$' } |
        ForEach-Object { Get-ItemProperty -Path $_.PSPath -ErrorAction SilentlyContinue } |
        Where-Object { $_.NetCfgInstanceId -and ($_.NetCfgInstanceId.ToLowerInvariant() -eq $guid.ToLowerInvariant()) } |
        Select-Object -First 1
    if (-not $entry) {
        return $false
    }

    $driverDesc = [string]$entry.DriverDesc
    if (Test-IsExcludedAdapterDescription $driverDesc) {
        return $false
    }
    $instId = [string]$entry.DeviceInstanceID
    if ([string]::IsNullOrWhiteSpace($instId) -or (-not $instId.ToLowerInvariant().StartsWith("usb\"))) {
        return $false
    }
    if (Test-IsAndroidUsbTetherDescription $driverDesc) {
        return $true
    }

    $enumProps = Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Enum\$instId" -ErrorAction SilentlyContinue
    if ($enumProps -and $enumProps.Service) {
        $svc = ([string]$enumProps.Service).Trim().ToLowerInvariant()
        $tetherServices = @("usbrndis6", "usb_rndis", "usbrndis", "rndismp", "rndismp6", "rndis", "usbncm", "cdcncm", "cdc_ncm")
        if ($tetherServices -contains $svc) {
            return $true
        }
    }

    $infSec = ([string]$entry.InfSection).Trim().ToLowerInvariant()
    if ($infSec.Contains("rndis") -or $infSec.Contains("usbncm") -or $infSec.Contains("cdcncm") -or $infSec.Contains("cdc_ncm")) {
        return $true
    }

    $ids = @([string]$entry.ComponentId, [string]$entry.MatchingDeviceId)
    if ($enumProps -and $enumProps.CompatibleIDs) {
        $ids += @($enumProps.CompatibleIDs)
    }
    foreach ($rawId in $ids) {
        $id = ([string]$rawId).ToLowerInvariant()
        if ($id.Contains("class_e0&subclass_01&prot_03") -or
            $id.Contains("class_02&subclass_0d&prot_00") -or
            $id.Contains("class_ef&subclass_04&prot_01")) {
            return $true
        }
    }
    return $false
}

$adapters = Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object {
    Test-IsAndroidUsbTetherAdapter $_
}

foreach ($adapter in $adapters) {
    $idx = $adapter.InterfaceIndex
    Set-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv4 -AutomaticMetric Enabled -ErrorAction SilentlyContinue
    Set-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv6 -AutomaticMetric Enabled -ErrorAction SilentlyContinue
    Set-DnsClient -InterfaceIndex $idx -RegisterThisConnectionsAddress $true -ErrorAction SilentlyContinue
    Write-Host "[OK] Restored AutomaticMetric on adapter '$($adapter.Name)' (ifIndex $idx)" -ForegroundColor Green
}
