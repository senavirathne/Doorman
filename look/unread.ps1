# unread.ps1: do apps that don't read what they get hold up all others?
. $PSScriptRoot/../trial/common.ps1
$ErrorActionPreference = 'Continue'
$world = Start-Trial world 'world', 1000, 1, 600

function Get-Speed {
    $speed = & $curl --silent --output NUL --max-time 4 --write-out '%{speed_download}' --resolve 'many.test:80:198.18.0.10' http://many.test/download
    [int]([double]$speed * 8 / 1e6)
}
function Get-Page { $watch = [Diagnostics.Stopwatch]::StartNew(); $page = Get-Site open.test; "$page after $($watch.ElapsedMilliseconds) ms" }

foreach ($with in $false, $true) {
    "== $(if ($with) { 'With' } else { 'Without' }) Doorman"
    if ($with) { $doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 400) }
    "before: $(Get-Speed) Mbit/s, $(Get-Page)"
    foreach ($count in 1, 20, 200) {
        $request = [Text.Encoding]::ASCII.GetBytes("GET /download HTTP/1.1`r`nHost: unread.test`r`nConnection: close`r`n`r`n")
        $unread = foreach ($number in 1..$count) {
            $client = [Net.Sockets.TcpClient]::new('198.18.0.10', 80)
            $client.GetStream().Write($request, 0, $request.Length)
            $client
        }
        Start-Sleep 1
        "$count connections that nobody reads ($([Math]::Round(($unread | ForEach-Object Available | Measure-Object -Sum).Sum / 1MB, 2)) MB wait): $((1..3 | ForEach-Object { Get-Speed }) -join ', ') Mbit/s, $(Get-Page)"
        $unread | ForEach-Object Dispose
    }
    $packet = [byte[]]::new(1200)
    $calls = foreach ($number in 1..20) {
        $client = [Net.Sockets.UdpClient]::new()
        $client.Connect('198.18.0.10', 7)
        foreach ($_ in 1..200) { $null = $client.Send($packet, $packet.Length) }
        $client
    }
    Start-Sleep 1
    "20 calls that nobody reads ($([Math]::Round(($calls | ForEach-Object Available | Measure-Object -Sum).Sum / 1KB)) KB wait): $((1..3 | ForEach-Object { Get-Speed }) -join ', ') Mbit/s, $(Get-Page)"
    $calls | ForEach-Object Dispose
    "after it: $(Get-Speed) Mbit/s, $(Get-Page)"
    if ($with) { Stop-Doorman $doorman; Get-Log | Select-String '^stopped' | ForEach-Object Line }
}
$world.Kill()
