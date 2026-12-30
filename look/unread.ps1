# unread.ps1: many connections get data that nobody reads. How long is the adapter full, and what do others notice?
. $PSScriptRoot/../trial/common.ps1
$ErrorActionPreference = 'Continue'
$world = Start-Trial world 'world', 1000, 1, 600

function Get-Page {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $page = & $curl --silent --show-error --max-time 3 --resolve 'open.test:80:198.18.0.10' http://open.test/ 2>&1 | Out-String
    if ($page -match 'This is open') { "$($watch.ElapsedMilliseconds)" } else { "NOTHING ($($page.Trim() -replace '\s+', ' '))" }
}
$request = [Text.Encoding]::ASCII.GetBytes("GET /download HTTP/1.1`r`nHost: unread.test`r`nConnection: close`r`n`r`n")

foreach ($with in $false, $true) {
    "== $(if ($with) { 'With' } else { 'Without' }) Doorman"
    if ($with) { $doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 400) }
    foreach ($count in 50, 200, 200, 500) {
        $before = if ($with) { @(Get-Log | Select-String LOOK).Count } else { 0 }
        $start = Get-Date
        $unread = foreach ($number in 1..$count) {
            $client = [Net.Sockets.TcpClient]::new()
            try { $client.Connect('198.18.0.10', 80); $client.GetStream().Write($request, 0, $request.Length) } catch { "    $_" | Write-Host }
            $client
        }
        "-- $count connections, open after $([int]((Get-Date) - $start).TotalMilliseconds) ms"
        $pages = foreach ($_ in 1..30) { "$([Math]::Round(((Get-Date) - $start).TotalSeconds, 1)) s: $(Get-Page)"; Start-Sleep -Milliseconds 100 }
        "    pages in ms: $($pages -join ' | ')"
        "    $([Math]::Round(($unread | ForEach-Object Available | Measure-Object -Sum).Sum / 1MB, 2)) MB wait"
        $unread | ForEach-Object Dispose
        Start-Sleep 1
        if ($with) { Get-Log | Select-String LOOK | Select-Object -Skip $before | Select-Object -First 12 | ForEach-Object { "    $($_.Line)" } }
    }
    if ($with) { Stop-Doorman $doorman; Get-Log | Select-String '^stopped' | ForEach-Object Line }
}
$world.Kill()
