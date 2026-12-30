$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$env:WSL_UTF8 = '1'

function Page {
    $result = curl.exe --silent --show-error --ipv4 --output NUL --connect-timeout 4 --max-time 8 --write-out '%{http_code}' https://example.com 2>&1 | Out-String
    $result.Trim() -replace '\s+', ' '
}
function Phone {
    $result = wsl.exe -d alpine -u root -- sh -c 'wget -q -O /dev/null -T 5 http://1.1.1.1 && echo yes || echo no' 2>&1 | Out-String
    $result.Trim() -replace '\s+', ' '
}
function Both($when) { "## $when`: PC $(Page), phone $(Phone)" }
function Forward($adapter, $how) { Set-NetIPInterface -InterfaceAlias $adapter -Forwarding $how; Start-Sleep 1 }

$main = (Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1).InterfaceAlias
New-VMSwitch -Name Phone -SwitchType Internal | Out-Null
"shares $main with vEthernet (Phone)"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' 2>&1
Get-CimInstance Win32_SystemDriver | Where-Object Name -match 'nat' | Format-Table Name, State, PathName | Out-String -Width 150
curl.exe --silent --show-error --fail --location --output alpine.tar.gz https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.0-x86_64.tar.gz
Set-Content "$env:USERPROFILE\.wslconfig" "[wsl2]`nnetworkingMode=bridged`nvmSwitch=Phone"
wsl.exe --import alpine C:\alpine alpine.tar.gz --version 2
wsl.exe -d alpine -u root -- sh -c 'ip addr; ip addr add 192.168.137.50/24 dev eth0; ip link set eth0 up; ip route replace default via 192.168.137.1; ip route; ping -c 2 192.168.137.1' 2>&1

Both 'without Doorman, the card forwards'
Forward $main Disabled
Both "without Doorman, the card doesn't forward"
Forward $main Enabled
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *'
$log = "$env:RUNNER_TEMP\look.log"
$doorman = Start-Process target\debug\doorman.exe "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
    Start-Sleep 6
    Both 'Doorman, the card forwards'
    Forward $main Disabled
    Both "Doorman, the card doesn't forward"
    Forward $main Enabled
    $router = (Get-NetRoute 0.0.0.0/0 -InterfaceAlias $main).NextHop
    foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { New-NetRoute $half -InterfaceAlias $main -NextHop $router -RouteMetric 5000 -PolicyStore ActiveStore | Out-Null }
    Start-Sleep 1
    Both 'Doorman, the card forwards and has the same routes with a high metric'
    foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { Remove-NetRoute $half -InterfaceAlias $main -Confirm:$false }
    Forward Doorman Enabled
    Both "Doorman, the card and Doorman's adapter forward"
    Forward $main Disabled
    Both "Doorman, only Doorman's adapter forwards"
    Get-Content $log | Select-Object -Last 25
} finally {
    Stop-Process $doorman
}
Start-Sleep 3
Forward $main Enabled
Both 'after Doorman, the card forwards'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main 'vEthernet (Phone)' off 2>&1
exit 0
