# hole.ps1 <mtu>: some downloads miss one packet for ten seconds. Do all other apps go on?
param([int]$mtu)
. $PSScriptRoot/../trial/common.ps1
$ErrorActionPreference = 'Continue'
$world = Start-Trial world 'world', 1000, 1, 600
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 400, '--mtu', $mtu)

function Get-Page {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $page = & $curl --silent --show-error --max-time 3 --resolve 'open.test:80:198.18.0.10' http://open.test/ 2>&1 | Out-String
    if ($page -match 'This is open') { "$($watch.ElapsedMilliseconds)" } else { "NOTHING ($($page.Trim() -replace '\s+', ' '))" }
}

foreach ($count in 1, 4, 16, 64) {
    "== $count downloads with a hole, packets of $mtu bytes"
    $start = Get-Date
    $downloads = foreach ($number in 1..$count) {
        Start-Process $curl '--silent', '--output', 'NUL', '--max-time', 25, '--write-out', '%{size_download}\n', '--resolve', 'hole.test:80:[2001:db8::10]', 'http://hole.test/download' -PassThru -NoNewWindow -RedirectStandardOutput "$out/hole-$number.txt"
    }
    $pages = foreach ($_ in 1..40) { "$([Math]::Round(((Get-Date) - $start).TotalSeconds, 1)) s: $(Get-Page)"; Start-Sleep -Milliseconds 250 }
    "    pages in ms: $($pages -join ' | ')"
    $downloads | Wait-Process
    "    the downloads got $(((1..$count | ForEach-Object { Get-Content "$out/hole-$_.txt" }) | Measure-Object -Sum).Sum / 1MB) MB. After them: $(Get-Page) ms"
}
Stop-Doorman $doorman
Get-Log | Select-String 'LOOK|^stopped' | Group-Object { $_.Line -replace '\d+', 'N' } | ForEach-Object { "$($_.Count) x $($_.Name)" }
Get-Log | Select-String 'LOOK the|LOOK there|^stopped' | Select-Object -First 40 | ForEach-Object Line
$world.Kill()
