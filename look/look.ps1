$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

function Page {
    $result = curl.exe --silent --show-error --ipv4 --output NUL --connect-timeout 4 --max-time 8 --write-out '%{http_code}' https://example.com 2>&1 | Out-String
    $result.Trim() -replace '\s+', ' '
}
function Udp { if ((nslookup.exe -type=A -timeout=2 -retry=1 example.org 1.1.1.1 2>&1 | Out-String) -match 'example.org\s+Address') { 'yes' } else { 'no' } }
function All($when) { "## $when`: PC $(Page), its UDP $(Udp)" }
function Metric($number) {
    foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { Set-NetRoute $half -InterfaceAlias Doorman -RouteMetric $number }
    Start-Sleep 1
}
function Hold { $script:policy = Start-Process look\target\release\look.exe "hold `"$program`" `"$main`" $router" -PassThru -NoNewWindow; Start-Sleep 1 }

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
try {
    Start-Sleep 5
    All 'Doorman alone'
    Metric 9000
    All 'routes with a bad metric'
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Enabled
    All 'routes with a bad metric, the card forwards'
    Hold
    All 'routes with a bad metric, the card forwards, a policy'
    Stop-Process $policy
    Metric 0
    All 'the card forwards'
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' 2>&1
    Start-Sleep 3
    All 'shared'
    Metric 9000
    All 'shared, routes with a bad metric'
    Hold
    All 'shared, routes with a bad metric, a policy'
    Get-NetRoute -InterfaceAlias Doorman, $main -AddressFamily IPv4 | Where-Object DestinationPrefix -match '/[01]$' | Format-Table InterfaceAlias, DestinationPrefix, NextHop, RouteMetric, InterfaceMetric | Out-String
    Stop-Process $policy
    Get-Content $log | Select-Object -Last 8
} finally {
    Stop-Process $doorman
}
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' off 2>&1
exit 0
