$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

function Page {
    $result = curl.exe --silent --show-error --ipv4 --output NUL --connect-timeout 4 --max-time 8 --write-out '%{http_code}' https://example.com 2>&1 | Out-String
    $result.Trim() -replace '\s+', ' '
}
function Udp { if ((nslookup.exe -type=A -timeout=2 -retry=1 example.org 1.1.1.1 2>&1 | Out-String) -match 'example.org\s+Address') { 'yes' } else { 'no' } }
function All($when) { "## $when`: PC $(Page), its UDP $(Udp)" }
function Packets($when) {
    pktmon.exe filter remove | Out-Null
    foreach ($address in '104.20.23.154', '172.66.147.243') { pktmon.exe filter add "a$address" -i $address | Out-Null }
    pktmon.exe start --capture --pkt-size 64 --file-name C:\packets.etl | Out-Null
    "## $when`: PC $(Page)"
    pktmon.exe stop | Out-Null
    pktmon.exe etl2txt C:\packets.etl --out C:\packets.txt | Out-Null
    # Each packet with the time, the component and the direction in front
    $before = ''
    Get-Content C:\packets.txt | ForEach-Object {
        if ($_ -match '::\S+ (\S+) .*Direction (\w+) .*Component (\d+)') { $before = "$($Matches[1].Substring(6, 7)) $($Matches[2]) $($Matches[3])$(if ($_ -match 'DropReason (.*?) , ') { " DROP $($Matches[1])" })" }
        elseif ($_ -match '\S') { "   $before $($_.Trim() -replace ', options.*?\]', '' -replace 'seq \d+, |win \d+, ', '')" }
    } | Select-Object -First 45 | ForEach-Object { $_.Substring(0, [Math]::Min(190, $_.Length)) }
}

$route = Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1
$main, $router = $route.InterfaceAlias, $route.NextHop
netsh.exe interface ipv4 set global routepolicies=enabled store=active
New-VMSwitch -Name Phone -SwitchType Internal | Out-Null
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *'
$log = "$env:RUNNER_TEMP\look.log"
$program = (Resolve-Path target\debug\doorman.exe).Path
$doorman = Start-Process $program "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
"it runs $((Get-Process -Id $doorman.Id).Path)"
pktmon.exe list | Select-Object -First 40
try {
    Start-Sleep 5
    All 'Doorman alone'
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Enabled
    All 'the card forwards'
    $policy = Start-Process look\target\release\look.exe "hold `"$program`" `"$main`" $router" -PassThru -NoNewWindow
    Start-Sleep 1
    All 'the card forwards, and there is a policy'
    Packets 'the card forwards, and there is a policy'
    Stop-Process $policy
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' 2>&1
    Start-Sleep 3
    $policy = Start-Process look\target\release\look.exe "hold `"$program`" `"$main`" $router" -PassThru -NoNewWindow
    Start-Sleep 1
    Packets 'the connection is shared, and there is a policy'
    Stop-Process $policy
    Get-Content $log | Select-Object -Last 8
} finally {
    Stop-Process $doorman
}
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' off 2>&1
exit 0
