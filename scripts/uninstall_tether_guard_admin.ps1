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

function Test-IsAndroidUsbTetherDescription {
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
            return $false
        }
    }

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

$adapters = Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object {
    Test-IsAndroidUsbTetherDescription $_.InterfaceDescription
}

foreach ($adapter in $adapters) {
    $idx = $adapter.InterfaceIndex
    Set-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv4 -AutomaticMetric Enabled -ErrorAction SilentlyContinue
    Set-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv6 -AutomaticMetric Enabled -ErrorAction SilentlyContinue
    Set-DnsClient -InterfaceIndex $idx -RegisterThisConnectionsAddress $true -ErrorAction SilentlyContinue
    Write-Host "[OK] Restored AutomaticMetric on adapter '$($adapter.Name)' (ifIndex $idx)" -ForegroundColor Green
}
