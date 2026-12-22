## @file   register-fin-check.ps1
#
#  @brief  Register a Windows scheduled task that syncs and runs fin alert checks
#
#  @date   2026-12-19
#  @author Aryan Kashem
#
#  @details Runs `fin check --sync` at the given times, from the repo root so data/fin.db and
#           .env resolve. Missed runs (laptop asleep) fire on wake. Needs a release build,
#           `cargo build --release -p cli`.
#           Usage  .\scripts\register-fin-check.ps1 [-Times 09:00,18:00] [-Unregister]

param(
    [string[]]$Times = @("09:00", "18:00"),
    [switch]$Unregister
)

$ErrorActionPreference = "Stop"
$TaskName = "fin check"
$Root = Split-Path -Parent $PSScriptRoot
$Exe = Join-Path $Root "target\release\fin.exe"

if ($Unregister) {
    Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
    Write-Host "Removed task '$TaskName'."
    return
}

if (-not (Test-Path $Exe)) {
    throw "fin.exe not found at $Exe, build it with: cargo build --release -p cli"
}

# Log each run next to the DB so failures are visible
$Log = Join-Path $Root "data\fin-check.log"
$Cmd = "`"$Exe`" check --sync >> `"$Log`" 2>&1"
$Action = New-ScheduledTaskAction -Execute "cmd.exe" -Argument "/c $Cmd" -WorkingDirectory $Root
$Triggers = $Times | ForEach-Object { New-ScheduledTaskTrigger -Daily -At $_ }
$Settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -DontStopIfGoingOnBatteries `
    -AllowStartIfOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes 10)

Register-ScheduledTask -TaskName $TaskName -Action $Action -Trigger $Triggers -Settings $Settings `
    -Description "Sync Wise/Plaid and run fin alert checks" -Force | Out-Null
Write-Host "Registered '$TaskName' at $($Times -join ', '). Log at $Log."
Write-Host "Run it now with: Start-ScheduledTask -TaskName '$TaskName'"
