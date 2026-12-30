# watchdog.ps1 <seconds>: if nobody has said anything for so long, it shows what Doorman is doing, and ends it.
param([int]$patience)
$ErrorActionPreference = 'Continue'
while ($true) {
    Start-Sleep 2
    $age = ((Get-Date) - (Get-Item $env:HEARTBEAT).LastWriteTime).TotalSeconds
    if ($age -gt $patience) { break }
}
"######## Nothing has happened for $([int]$age) s. The last was: $(Get-Content $env:HEARTBEAT)"
$service = Get-CimInstance Win32_Service -Filter "Name = 'Doorman'"
$service | Format-List State, Status, ProcessId, ExitCode | Out-String
$doorman = Get-Process doorman -ErrorAction SilentlyContinue
$doorman | Format-Table Id, StartTime, TotalProcessorTime, @{ n = 'Threads'; e = { $_.Threads.Count } }, Path | Out-String -Width 160
Get-Content "$env:ProgramData\Doorman\*problem*" -ErrorAction SilentlyContinue | Select-Object -Last 15
Get-NetRoute -AddressFamily IPv4 | Where-Object DestinationPrefix -match '/[01]$' | Format-Table InterfaceAlias, DestinationPrefix, NextHop, RouteMetric | Out-String
$debugger = Get-Item "C:\Program Files (x86)\Windows Kits\10\Debuggers\$(if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' })\cdb.exe" -ErrorAction SilentlyContinue
"debugger: $debugger"
foreach ($process in $doorman) {
    if ($debugger) { & $debugger -pv -p $process.Id -y (Resolve-Path target\release) -c '~*k 30; q' 2>&1 | Where-Object { $_ -notmatch '^\s*$|ModLoad|^\*\*\*' } | Select-Object -First 700 }
    "ends $($process.Id)"
    Stop-Process $process -Force
}
Start-Sleep 5
"curl: $(curl.exe --silent --show-error --max-time 10 --output NUL --write-out '%{http_code}' https://example.com 2>&1)"
