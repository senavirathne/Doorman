# after.ps1 <cycles>: starts and stops the firewall while apps connect, as the stress test does. Then it looks at what the apps
# do that don't end.
param([int]$cycles)
$ErrorActionPreference = 'Continue'
$firewall = (Resolve-Path target/debug/doorman.exe).Path
$rules = "$env:RUNNER_TEMP\doorman.rules"
Set-Content $rules 'allow * *'
New-Service Doorman -BinaryPathName "`"$firewall`" --rules `"$rules`" run" -StartupType Manual | Out-Null
$sites = 'https://example.com', 'http://1.1.1.1', 'https://github.com'
$stop = "$env:RUNNER_TEMP\stop.txt"
Remove-Item $stop -ErrorAction SilentlyContinue
# Each says how long each site has taken
$apps = 1..4 | ForEach-Object { Start-Job {
    param($sites, $stop)
    while (-not (Test-Path $stop)) {
        foreach ($site in $sites) {
            $start = Get-Date
            $out = curl.exe --silent --show-error --max-time 5 --output NUL --write-out '%{http_code} names %{time_namelookup} connected %{time_connect} tls %{time_appconnect} all %{time_total}' $site 2>&1 | Out-String
            $time = ((Get-Date) - $start).TotalSeconds
            if ($time -gt 5.5) { "$($start.ToString('HH:mm:ss')) $site took $([int]$time) s: $($out.Trim() -replace '\s+', ' ')" }
        }
    }
} -ArgumentList $sites, $stop }
foreach ($cycle in 1..$cycles) {
    & $firewall start
    if ($cycle % 3 -eq 0) { Start-Sleep 2 }
    & $firewall quit
}
"the last one ended at $((Get-Date).ToString('HH:mm:ss'))"
$end = Get-Date
foreach ($second in 1..40) {
    $running = Get-Process curl -ErrorAction SilentlyContinue | Where-Object { ((Get-Date) - $_.StartTime).TotalSeconds -gt 5.5 }
    foreach ($process in $running) {
        "after $([int]((Get-Date) - $end).TotalSeconds) s: curl $($process.Id) runs since $([int]((Get-Date) - $process.StartTime).TotalSeconds) s, $((Get-CimInstance Win32_Process -Filter "ProcessId = $($process.Id)").CommandLine -replace '.*all %\S+ ?')"
        Get-NetTCPConnection -OwningProcess $process.Id -ErrorAction SilentlyContinue | ForEach-Object { "      $($_.LocalAddress):$($_.LocalPort) -> $($_.RemoteAddress):$($_.RemotePort) $($_.State)" }
    }
    if ($second % 5 -eq 0) {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $page = curl.exe --silent --show-error --max-time 5 --output NUL --write-out '%{http_code} names %{time_namelookup} connected %{time_connect} tls %{time_appconnect} all %{time_total}' https://example.com 2>&1 | Out-String
        "after $([int]((Get-Date) - $end).TotalSeconds) s: a new page takes $($watch.ElapsedMilliseconds) ms: $($page.Trim())"
    }
    Start-Sleep 1
}
Set-Content $stop 'yes'
foreach ($app in $apps) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $app | Wait-Job -Timeout 60 | Out-Null
    "app $($app.Id) $($app.State) after $($watch.ElapsedMilliseconds) ms. What took long:"
    $app | Receive-Job | Select-Object -Last 25 | ForEach-Object { "      $_" }
}
