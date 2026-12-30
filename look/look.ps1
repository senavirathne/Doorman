$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$env:WSL_UTF8 = '1'

function Page {
    $result = curl.exe --silent --show-error --ipv4 --output NUL --connect-timeout 4 --max-time 8 --write-out '%{http_code}' https://example.com 2>&1 | Out-String
    $result.Trim() -replace '\s+', ' '
}
function Udp { if ((nslookup.exe -type=A -timeout=3 example.org 1.1.1.1 2>&1 | Out-String) -match 'example.org\s+Address') { 'yes' } else { 'no' } }
function Phone {
    if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { return 'not tried' }
    $result = wsl.exe -d alpine -u root -- sh -c 'wget -q -O /dev/null -T 5 http://1.1.1.1 && echo yes || echo no' 2>&1 | Out-String
    $result.Trim() -replace '\s+', ' '
}
function All($when) { "## $when`: PC $(Page), its UDP $(Udp), phone $(Phone)" }
function With-Policy($when, $words) {
    $policy = Start-Process look\target\release\look.exe $words -PassThru -NoNewWindow
    Start-Sleep 1
    All $when
    if (-not $policy.HasExited) { Stop-Process $policy }
    Start-Sleep 1
}

$route = Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1
$main, $router = $route.InterfaceAlias, $route.NextHop
New-VMSwitch -Name Phone -SwitchType Internal | Out-Null
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' 2>&1
if ($env:PROCESSOR_ARCHITECTURE -ne 'ARM64') {
    curl.exe --silent --show-error --fail --location --output alpine.tar.gz https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.0-x86_64.tar.gz
    Set-Content "$env:USERPROFILE\.wslconfig" "[wsl2]`nnetworkingMode=bridged`nvmSwitch=Phone"
    wsl.exe --import alpine C:\alpine alpine.tar.gz --version 2
}
Start-Sleep 5
netsh.exe interface ipv4 show global | Select-String -Pattern 'olic'
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *'
$log = "$env:RUNNER_TEMP\look.log"
$program = (Resolve-Path target\debug\doorman.exe).Path
All 'without Doorman'
$doorman = Start-Process $program "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
    Start-Sleep 6
    All 'Doorman alone'
    With-Policy 'a policy, but policies are off' "`"$program`" `"$main`" $router"
    netsh.exe interface ipv4 set global routepolicies=enabled store=active
    netsh.exe interface ipv4 show global | Select-String -Pattern 'olic'
    All 'Doorman alone, policies are on'
    With-Policy 'a policy with the adapter and the router' "`"$program`" `"$main`" $router"
    With-Policy 'the router in the other order' "`"$program`" `"$main`" $router host"
    With-Policy 'a policy with the adapter alone' "`"$program`" `"$main`""
    All 'Doorman alone again'
    Get-Content $log | Select-Object -Last 15
} finally {
    Stop-Process $doorman
}
Start-Sleep 3
All 'after Doorman'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' off 2>&1
exit 0
