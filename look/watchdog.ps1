# watchdog.ps1 <name> <seconds>: tells GitHub every two minutes what goes on here. If nothing has happened for so long, it shows
# what Doorman is doing, and ends it. If there still is no internet, it restarts Windows, so that somebody hears of it.
param([string]$name, [int]$patience)
$ErrorActionPreference = 'Continue'
. C:\look\tell.ps1
$id, $told = $null, [datetime]::MinValue
while ($true) {
    Start-Sleep 2
    $age = ((Get-Date) - (Get-Item $env:HEARTBEAT).LastWriteTime).TotalSeconds
    if ($age -gt $patience) { break }
    if (((Get-Date) - $told).TotalSeconds -gt 120) {
        $told = Get-Date
        $id = Send-Check "heartbeat: $name" (Get-Content $env:HEARTBEAT) (Get-Content $env:HEARTBEAT) $id
    }
}
& {
    "######## Nothing has happened for $([int]$age) s. The last was: $(Get-Content $env:HEARTBEAT)"
    Get-CimInstance Win32_Service -Filter "Name = 'Doorman'" | Format-List State, Status, ProcessId, ExitCode | Out-String
    $doorman = Get-Process doorman -ErrorAction SilentlyContinue
    $doorman | Format-Table Id, StartTime, TotalProcessorTime, @{ n = 'Threads'; e = { $_.Threads.Count } }, Path | Out-String -Width 160
    Get-Content "$env:ProgramData\Doorman\*problem*" -ErrorAction SilentlyContinue | Select-Object -Last 15
    Get-NetAdapter | Format-Table Name, InterfaceDescription, Status, LinkSpeed | Out-String -Width 160
    Get-NetRoute -AddressFamily IPv4 | Where-Object DestinationPrefix -match '/[01]$' | Format-Table InterfaceAlias, DestinationPrefix, NextHop, RouteMetric | Out-String
    Get-NetTCPConnection | Group-Object State | Format-Table Name, Count | Out-String
    "curl: $(curl.exe --silent --show-error --max-time 10 --output NUL --write-out '%{http_code}' https://example.com 2>&1)"
    $debugger = Get-Item "C:\Program Files (x86)\Windows Kits\10\Debuggers\$(if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' })\cdb.exe" -ErrorAction SilentlyContinue
    "debugger: $debugger"
    foreach ($process in $doorman) {
        if ($debugger) { & $debugger -pv -p $process.Id -y (Resolve-Path target\release) -c '~*k 30; q' 2>&1 | Where-Object { $_ -notmatch '^\s*$|ModLoad|^\*\*\*' } | Select-Object -First 700 }
        "ends $($process.Id)"
        Stop-Process $process -Force
    }
    Start-Sleep 5
    "curl after that: $(curl.exe --silent --show-error --max-time 10 --output NUL --write-out '%{http_code}' https://example.com 2>&1)"
} 2>&1 | Tee-Object C:\look\watchdog.txt
Send-Check "stuck: $name" 'The watchdog has acted' (Get-Content C:\look\watchdog.txt -Raw)
if ((Get-Content C:\look\watchdog.txt -Tail 1) -notmatch '200') { Restart-Computer -Force }
