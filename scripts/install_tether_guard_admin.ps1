#Requires -RunAsAdministrator
<#
.SYNOPSIS
    Installs NectAda's hardened Windows Local-Only USB Tethering Guard.
    Writes `C:\Program Files\NectAda\nectada_tether_guard.ps1` with strict Admin/SYSTEM ACLs,
    registers Scheduled Task `\NectAda\UsbTetherLocalOnlyGuard` triggered on network profile
    events (10000 and 4004), and immediately strips default routes on any active Android USB
    Tethering adapter so 0% of PC internet traffic routes through the phone.
#>

$ErrorActionPreference = "Stop"

$InstallDir   = "C:\Program Files\NectAda"
$TargetScript = Join-Path $InstallDir "nectada_tether_guard.ps1"
$TaskPath     = "\NectAda\"
$TaskName     = "UsbTetherLocalOnlyGuard"

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

# Lock directory permissions (preserving LOCAL SERVICE RX for nectada_vcam.dll in the same directory)
icacls $InstallDir /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:(OI)(CI)F" "BUILTIN\Administrators:(OI)(CI)F" "NT AUTHORITY\LOCAL SERVICE:(OI)(CI)RX" "BUILTIN\Users:(OI)(CI)RX" | Out-Null

$GuardScript = @'
# NectAda Local-Only USB Tethering Guard
# Automatically strips default routes (0.0.0.0/0 and ::/0) and sets metric 9999 on
# Android USB Tethering adapters (Remote NDIS / UsbNcm / CDC NCM) while never touching
# PCIe Ethernet, Wi-Fi, VPNs, WSL, Hyper-V, or USB-to-Ethernet dongles.

$ErrorActionPreference = "SilentlyContinue"

if (Test-Path "C:\ProgramData\NectAda\tether_guard_paused.flag") {
    exit 0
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

function Test-IsPrivateIpv4 {
    param([string]$Ip)
    if ([string]::IsNullOrWhiteSpace($Ip)) {
        return $false
    }
    return $Ip -match '^(10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[0-1])\.)'
}

$adapters = Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object {
    $_.Status -eq "Up" -and (Test-IsAndroidUsbTetherDescription $_.InterfaceDescription)
}

foreach ($adapter in $adapters) {
    $idx = $adapter.InterfaceIndex
    $privateIps = Get-NetIPAddress -InterfaceIndex $idx -AddressFamily IPv4 -ErrorAction SilentlyContinue |
        Where-Object { Test-IsPrivateIpv4 $_.IPAddress }
    if (-not $privateIps) {
        continue
    }

    Set-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv4 -InterfaceMetric 9999 -AutomaticMetric Disabled -ErrorAction SilentlyContinue
    Set-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv6 -InterfaceMetric 9999 -AutomaticMetric Disabled -ErrorAction SilentlyContinue
    Remove-NetRoute -InterfaceIndex $idx -DestinationPrefix "0.0.0.0/0" -Confirm:$false -ErrorAction SilentlyContinue
    Remove-NetRoute -InterfaceIndex $idx -DestinationPrefix "::/0" -Confirm:$false -ErrorAction SilentlyContinue
    Set-DnsClient -InterfaceIndex $idx -RegisterThisConnectionsAddress $false -ErrorAction SilentlyContinue
}
'@

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($TargetScript, $GuardScript, $utf8NoBom)

# Lock script file permissions: SYSTEM + Administrators = Full, Users = Read & Execute only (no inheritance)
icacls $TargetScript /inheritance:r /grant:r "NT AUTHORITY\SYSTEM:F" "BUILTIN\Administrators:F" "BUILTIN\Users:RX" | Out-Null

$TaskXml = @"
<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>NectAda</Author>
    <Description>Automatically strips default internet routes (0.0.0.0/0 and ::/0) and sets metric 9999 on Android USB Tethering adapters so NectAda uses USB Tethering strictly local-only.</Description>
  </RegistrationInfo>
  <Triggers>
    <EventTrigger>
      <Enabled>true</Enabled>
      <Subscription>&lt;QueryList&gt;&lt;Query Id="0" Path="Microsoft-Windows-NetworkProfile/Operational"&gt;&lt;Select Path="Microsoft-Windows-NetworkProfile/Operational"&gt;*[System[(EventID=10000 or EventID=4004)]]&lt;/Select&gt;&lt;/Query&gt;&lt;/QueryList&gt;</Subscription>
    </EventTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Queue</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>true</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT1M</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>powershell.exe</Command>
      <Arguments>-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "$TargetScript"</Arguments>
    </Exec>
  </Actions>
</Task>
"@

Register-ScheduledTask -TaskPath $TaskPath -TaskName $TaskName -Xml $TaskXml -Force | Out-Null

# Immediately lock down any currently connected Android USB Tethering adapter
& $TargetScript

Write-Host "[OK] Installed NectAda Local-Only USB Tether Guard at $TargetScript" -ForegroundColor Green
Write-Host "[OK] Registered Scheduled Task $TaskPath$TaskName (NT AUTHORITY\SYSTEM)" -ForegroundColor Green
icacls $TargetScript
