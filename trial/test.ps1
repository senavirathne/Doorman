# test.ps1: tries the relay in the test network. It needs an administrator.
. $PSScriptRoot/common.ps1

Write-Host '== The test network, without Doorman'
$world = Start-Trial world 'world', 1000, 5, 900
Check 'a server answers over IPv4' { (Get-Site direct.test) -eq 'This is direct.test.' }
Check 'a server answers over IPv6' { (Get-Site direct.test '[2001:db8::10]') -eq 'This is direct.test.' }

Write-Host '== With Doorman'
$otherCurl = "$out/Blocked app.exe"
Copy-Item $curl $otherCurl
$rules = '--block-site', 'blocked.test', '--block-app', $otherCurl, '--limit', 'slow.test=4'
$doorman = Start-Trial doorman (@('run') + $scope + $rules + '--seconds', 800)
Get-NetAdapter | Where-Object InterfaceDescription -match 'Doorman|Wintun' | Format-Table Name, InterfaceDescription, Status -AutoSize | Out-String | Write-Host

Check 'a server answers over IPv4' { (Get-Site open.test) -eq 'This is open.test.' }
Check 'a server answers over IPv6' { (Get-Site open.test '[2001:db8::10]') -eq 'This is open.test.' }
$failed = foreach ($number in 1..100) {
    $length = & $curl --silent --show-error --max-time 5 --output NUL --write-out '%{size_download}' --resolve 'many.test:80:198.18.0.10' http://many.test/download/1000000 2>&1
    if ("$length" -ne '1000000') { "${number}: $length" }
}
Check "a hundred downloads in a row are complete $($failed -join '; ')" { -not $failed }
Check 'Doorman knows the app and the site' { Wait-Until 7 { @(Get-Log | Select-String 'curl\.exe\t.*curl\.exe\topen\.test\t.*allowed').Count -eq 2 } }
Check 'a blocked site is out of reach over IPv4' { (Get-Site blocked.test) -match 'reset|Recv failure' }
Check 'a blocked site is out of reach over IPv6' { (Get-Site www.blocked.test '[2001:db8::10]') -match 'reset|Recv failure' }
Check 'another site at the same address is not' { (Get-Site notblocked.test) -eq 'This is notblocked.test.' }
function Get-SiteLate([string]$name) {
    $client = [Net.Sockets.TcpClient]::new('198.18.0.10', 80)
    try {
        Start-Sleep 2
        $stream = $client.GetStream()
        $stream.ReadTimeout = 5000
        $stream.Write([Text.Encoding]::ASCII.GetBytes("GET / HTTP/1.1`r`nHost: $name`r`nConnection: close`r`n`r`n"))
        [IO.StreamReader]::new($stream).ReadToEnd()
    } catch { "$_" } finally { $client.Dispose() }
}
Check 'a blocked site stays out of reach if the app waits until it says which one it wants' { (Get-SiteLate blocked.test) -notmatch 'This is' -and (Get-SiteLate open.test) -match 'This is open' }
Check 'a blocked app is out of reach of all sites' { (Get-Site open.test -program $otherCurl) -match 'connect' }
Check 'over IPv6 too' { (Get-Site open.test '[2001:db8::10]' $otherCurl) -match 'connect' }
foreach ($address in '198.18.0.10', '[2001:db8::10]') {
    $speed = & $curl --silent --output NUL --write-out '%{speed_download}' --resolve "slow.test:80:$address" http://slow.test/download/2500000
    $speed = [double]$speed * 8 / 1e6
    Check "a limit of 4 Mbit/s leads to $($speed.ToString('0.0')) Mbit/s at $address" { $speed -gt 3.6 -and $speed -lt 4.4 }
}

Start-Sleep 5
Write-Host '== The end'
Get-Log | Write-Host
Check 'Doorman ends when it should' { Stop-Doorman $doorman; $doorman.ExitCode -eq 0 }
Check 'its adapter is gone' { -not (Get-NetAdapter -IncludeHidden -Name Doorman -ErrorAction SilentlyContinue) }
Check 'the network works as before' { (Get-Site direct.test) -eq 'This is direct.test.' }

Write-Host '== A crash'
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 300)
Check 'a server answers' { (Get-Site open.test) -eq 'This is open.test.' }
$start = Get-Date
$doorman.Kill()
Check 'the network works again within five seconds' { Wait-Until 5 { (Get-Site direct.test) -eq 'This is direct.test.' } }
Write-Host "        after $([int]((Get-Date) - $start).TotalMilliseconds) ms"
Check 'its adapter is gone' { -not (Get-NetAdapter -IncludeHidden -Name Doorman -ErrorAction SilentlyContinue) }

Write-Host '== Off and on again, every eight seconds'
$doorman = Start-Trial doorman (@('run') + $scope + '--block-site', 'blocked.test', '--turns', 8, '--seconds', 120)
$file = "$out/long.bin"
$download = Start-Process $curl '--silent', '--max-time', 30, '--limit-rate', '2M', '--output', $file, '--resolve', 'long.test:80:198.18.0.10', 'http://long.test/download' -PassThru -NoNewWindow
$packets = Start-Process $trial 'answers', '198.18.0.10', 27 -RedirectStandardOutput "$out/packets.txt" -PassThru -NoNewWindow
$null = $download.Handle, $packets.Handle # so that their exit codes stay known
function Get-Size {
    $open = [IO.File]::Open($file, 'Open', 'Read', 'ReadWrite')
    try { $open.Length } finally { $open.Dispose() }
}
function Wait-Turn([string]$to, [int]$count) { Wait-Until 12 { @(Get-Log | Select-String "access to Doorman: $to").Count -ge $count } }
Check 'on: the site is blocked' { (Get-Site blocked.test) -match 'reset|Recv failure' }
Check 'off: the site opens' { (Wait-Turn Off 1) -and (Get-Site blocked.test) -eq 'This is blocked.test.' }
Check 'the open download goes on' { $before = Get-Size; Start-Sleep 2; (Get-Size) -gt $before }
Check 'on: the site is blocked again' { (Wait-Turn Open 2) -and (Get-Site blocked.test) -match 'reset|Recv failure' }
Check 'the open download goes on' { $before = Get-Size; Start-Sleep 2; (Get-Size) -gt $before }
$download.WaitForExit()
$packets.WaitForExit()
Check "nothing has cut off the download ($($download.ExitCode))" { $download.ExitCode -eq 28 } # only its time was over
$answers = Get-Content "$out/packets.txt" | ConvertFrom-Json
Check "a call goes on: $($answers.lost) of $($answers.sent) packets are lost" { $answers.lost -lt 5 }
Get-Log | Select-String -NotMatch '^udp' | Write-Host
Stop-Doorman $doorman
$doorman = Start-Trial doorman (@('run') + $scope + '--turns', 5, '--seconds', 60)
Check 'off, and nobody needs Doorman: nothing leads there' {
    (Wait-Until 12 { Get-Log | Select-String -Quiet 'Off { stay: \[false, false\] }' }) -and
    -not (Get-NetRoute -InterfaceAlias Doorman -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue)
}
Stop-Doorman $doorman

$world.Kill()
exit $script:failed
