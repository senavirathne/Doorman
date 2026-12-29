# filter.ps1: the same tasks with Windows' own filter alone, without an adapter.
. $PSScriptRoot/common.ps1
$world = Start-Trial world 'world', 200, 5, 900
$app = "$out/Tested app.exe"
Copy-Item $curl $app -Force

# Windows removes the filters of a program when it has ended.
function Stop-Filter($process) {
    $process.Kill()
    $process.WaitForExit()
}

Write-Host '== An app'
$filter = Start-Trial filter 'filter', '--block-app', $app, '--watch', '--seconds', 300
Check 'a blocked app is out of reach over IPv4' { (Get-Site open.test -program $app) -match 'connect' }
Check 'a blocked app is out of reach over IPv6' { (Get-Site open.test '[2001:db8::10]' $app) -match 'connect' }
Check 'another app is not' { (Get-Site open.test) -eq 'This is open.test.' }
Check 'the filter says which app has a connection' { Wait-Until 5 { Select-String -Quiet 'allowed\t.*\\curl\.exe\t6\t.*198\.18\.0\.10:80' "$out/filter.txt" } }
Check 'and which one it has blocked' { Wait-Until 5 { Select-String -Quiet 'blocked\t.*\\tested app\.exe\t6\t.*198\.18\.0\.10:80' "$out/filter.txt" } }
Stop-Filter $filter

Write-Host '== A connection that is open already'
$download = Start-Process $app '--silent', '--max-time', '30', '--output', 'NUL', 'http://198.18.0.10/download' -PassThru -NoNewWindow
$null = $download.Handle
Start-Sleep 2
Check 'a download goes on' { -not $download.HasExited }
$start = Get-Date
$filter = Start-Trial filter 'filter', '--block-app', $app, '--seconds', 300
Check 'it ends when its app is blocked' { $download.WaitForExit(20000) -and $download.ExitCode -ne 28 }
Write-Host "        after $([int]((Get-Date) - $start).TotalMilliseconds) ms, curl says $($download.ExitCode)"
Stop-Filter $filter

Write-Host '== A site'
$filter = Start-Trial filter 'filter', '--block-to', '198.18.0.10/32', '--seconds', 300
Check 'its address is out of reach' { (Get-Site blocked.test) -match 'connect' }
$other = Get-Site open.test
Write-Host "        another site at the same address: $(if ($other -match 'This is') { 'still there' } else { 'out of reach too' })"
Stop-Filter $filter

Write-Host '== A speed limit, with the policies that Windows has for that, over the real network card'
$file = "$out/upload.bin"
[IO.File]::WriteAllBytes($file, [byte[]]::new(3MB))
function Show-Speeds([string]$when) {
    $up = & $app --silent --output NUL --write-out '%{speed_upload}' --max-time 30 --request POST --data-binary "@$file" https://speed.cloudflare.com/__up
    $down = & $app --silent --output NUL --write-out '%{speed_download}' --max-time 30 'https://speed.cloudflare.com/__down?bytes=20000000'
    Write-Host ("        ${when}: upload {0:0.0} Mbit/s, download {1:0.0} Mbit/s" -f ([double]$up * 8 / 1e6), ([double]$down * 8 / 1e6))
}
Show-Speeds 'without a limit'
$qos = 'HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\QoS'
New-Item $qos -Force | Out-Null
Set-ItemProperty $qos 'Do not use NLA' '1' # else the policies are only for the networks of companies
New-NetQosPolicy -Name DoormanTrial -AppPathNameMatchCondition 'Tested app.exe' -ThrottleRateActionBitsPerSecond 4000000 -PolicyStore ActiveStore | Out-Null
Start-Sleep 3
Show-Speeds 'with a limit of 4 Mbit/s'
Remove-NetQosPolicy -Name DoormanTrial -PolicyStore ActiveStore -Confirm:$false

Write-Host '== Names, from the questions that apps ask Windows'
wevtutil.exe set-log Microsoft-Windows-DNS-Client/Operational /enabled:true /quiet:true
$start = Get-Date
& $curl --silent --output NUL https://example.com/
Invoke-WebRequest https://www.wikipedia.org/ | Out-Null
$edge = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
Start-Process $edge '--headless', '--disable-gpu', '--no-first-run', "--user-data-dir=$out\edge", '--dump-dom', 'https://www.rust-lang.org/' -RedirectStandardOutput "$out/edge.txt" -Wait
Start-Sleep 2
$events = Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-DNS-Client/Operational'; Id = 3008; StartTime = $start } -ErrorAction SilentlyContinue
foreach ($name in 'example.com', 'www.wikipedia.org', 'www.rust-lang.org') {
    $found = @($events | Where-Object { $_.Properties[0].Value -eq $name })
    Write-Host "        ${name}: $($found.Count) events$(if ($found) { ", from process $($found[0].ProcessId): $($found[0].Properties[4].Value)" })"
}

$world.Kill()
exit $script:failed
