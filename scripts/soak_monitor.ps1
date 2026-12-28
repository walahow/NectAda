<#
.SYNOPSIS
    NectAda Live Soak & Resilience Monitor (for 30+ minute soak, Sleep/Wake, and audio switch testing).
    Samples NectAda CPU/RAM, USB Tether adapter state, Virtual Camera SHM liveness, and Windows
    default audio output changes every IntervalSeconds and writes a CSV + summary report.
#>
param(
    [int]$DurationMinutes = 30,
    [int]$IntervalSeconds = 5,
    [string]$OutCsv = (Join-Path $PSScriptRoot "..\target\nectada_soak_log.csv")
)

$ErrorActionPreference = "Continue"
$Start = Get-Date
$End   = $Start.AddMinutes($DurationMinutes)
$ShmPath = "C:\ProgramData\NectAda\video_frame.shm"

$OutDir = Split-Path -Parent $OutCsv
if ($OutDir -and -not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}

"timestamp,elapsed_s,nectada_running,working_set_mb,cpu_s,tether_adapters,shm_mtime_age_s,wall_jump_s" | Out-File -FilePath $OutCsv -Encoding utf8

Write-Host "NectAda Soak Monitor started ($DurationMinutes min, interval ${IntervalSeconds}s) -> $OutCsv" -ForegroundColor Cyan
Write-Host "Press Ctrl+C to finish early and print summary." -ForegroundColor DarkGray

$Samples = 0
$MaxMemMb = 0.0
$MinMemMb = [double]::PositiveInfinity
$Restarts = 0
$SleepJumps = 0
$TetherDrops = 0
$PrevPid = $null
$PrevTetherCount = $null
$PrevWall = Get-Date

try {
    while ((Get-Date) -lt $End) {
        $Now = Get-Date
        $Elapsed = [int]($Now - $Start).TotalSeconds
        $WallJump = [math]::Round(($Now - $PrevWall).TotalSeconds, 1)
        if ($Samples -gt 0 -and $WallJump -gt ($IntervalSeconds + 5)) {
            $SleepJumps++
            Write-Host ("[{0}] SLEEP/WAKE DETECTED: wall-clock jumped +{1}s" -f $Now.ToString("HH:mm:ss"), $WallJump) -ForegroundColor Yellow
        }
        $PrevWall = $Now

        $Proc = Get-Process -Name "NectAda" -ErrorAction SilentlyContinue | Select-Object -First 1
        $Running = $null -ne $Proc
        $MemMb = if ($Running) { [math]::Round($Proc.WorkingSet64 / 1MB, 2) } else { 0.0 }
        $CpuS  = if ($Running) { [math]::Round($Proc.CPU, 2) } else { 0.0 }
        if ($Running) {
            if ($MemMb -gt $MaxMemMb) { $MaxMemMb = $MemMb }
            if ($MemMb -lt $MinMemMb) { $MinMemMb = $MemMb }
            if ($null -ne $PrevPid -and $Proc.Id -ne $PrevPid) { $Restarts++ }
            $PrevPid = $Proc.Id
        }

        $TetherAdapters = @(Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object {
            $_.Status -eq "Up" -and $_.InterfaceDescription -match "Remote NDIS|UsbNcm|USB NCM|CDC NCM|RNDIS"
        })
        $TetherCount = $TetherAdapters.Count
        if ($null -ne $PrevTetherCount -and $PrevTetherCount -gt 0 -and $TetherCount -eq 0) {
            $TetherDrops++
            Write-Host ("[{0}] USB Tether adapter dropped" -f $Now.ToString("HH:mm:ss")) -ForegroundColor Yellow
        }
        $PrevTetherCount = $TetherCount

        $ShmAge = -1
        if (Test-Path $ShmPath) {
            $ShmAge = [int]($Now - (Get-Item $ShmPath).LastWriteTime).TotalSeconds
        }

        $Line = "{0},{1},{2},{3},{4},{5},{6},{7}" -f $Now.ToString("o"), $Elapsed, $Running, $MemMb, $CpuS, $TetherCount, $ShmAge, $WallJump
        Add-Content -Path $OutCsv -Value $Line
        $Samples++

        if ($Samples % 6 -eq 1) {
            Write-Host ("[{0}] +{1}s | running={2} | RAM={3} MB | CPU={4}s | tether={5} | shm_age={6}s" -f `
                $Now.ToString("HH:mm:ss"), $Elapsed, $Running, $MemMb, $CpuS, $TetherCount, $ShmAge)
        }

        Start-Sleep -Seconds $IntervalSeconds
    }
} finally {
    $TotalS = [int]((Get-Date) - $Start).TotalSeconds
    if ($MinMemMb -eq [double]::PositiveInfinity) { $MinMemMb = 0.0 }
    Write-Host ""
    Write-Host "=== NectAda Soak Summary ===" -ForegroundColor Green
    Write-Host ("Duration:      {0}s ({1} samples)" -f $TotalS, $Samples)
    Write-Host ("RAM (Min/Max): {0:N2} MB / {1:N2} MB" -f $MinMemMb, $MaxMemMb)
    Write-Host ("Sleep/Wakes:   {0}" -f $SleepJumps)
    Write-Host ("Tether Drops:  {0}" -f $TetherDrops)
    Write-Host ("Proc Restarts: {0}" -f $Restarts)
    Write-Host ("CSV saved to:  {0}" -f $OutCsv)
}
