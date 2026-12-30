$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$route = Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1
$main, $router = $route.InterfaceAlias, $route.NextHop
$own = (Get-NetIPAddress -InterfaceAlias $main -AddressFamily IPv4).IPAddress
netsh.exe interface ipv4 set global routepolicies=enabled store=active
New-VMSwitch -Name Phone -SwitchType Internal | Out-Null
$nowhere = 'vEthernet (Phone)'
Start-Sleep 3
New-NetIPAddress -InterfaceAlias $nowhere -IPAddress 192.168.137.1 -PrefixLength 24 | Out-Null
Start-Sleep 4
"## as it is: $main, $router, $own"
look\target\release\look.exe $main $router $own
foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { New-NetRoute $half -InterfaceAlias $nowhere -RouteMetric 0 -PolicyStore ActiveStore | Out-Null }
try {
    '## the routes lead nowhere, the card doesn''t forward'
    look\target\release\look.exe $main $router $own
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Enabled
    '## the routes lead nowhere, the card forwards'
    look\target\release\look.exe $main $router $own
} finally {
    foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { Remove-NetRoute $half -InterfaceAlias $nowhere -Confirm:$false }
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Disabled
}
exit 0
