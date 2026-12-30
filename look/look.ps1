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
# A router that Windows believes in. It takes everything, and never answers.
New-NetNeighbor -InterfaceAlias $nowhere -IPAddress 192.168.137.77 -LinkLayerAddress 02-00-00-00-00-07 -State Permanent | Out-Null
Start-Sleep 4
foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { New-NetRoute $half -InterfaceAlias $nowhere -NextHop 192.168.137.77 -RouteMetric 0 -PolicyStore ActiveStore | Out-Null }
try {
    '## the routes lead away, the card doesn''t forward'
    look\target\release\look.exe $main $router $own
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Enabled
    Start-Sleep 1
    '## the routes lead away, the card forwards'
    look\target\release\look.exe $main $router $own
} finally {
    foreach ($half in '0.0.0.0/1', '128.0.0.0/1') { Remove-NetRoute $half -InterfaceAlias $nowhere -Confirm:$false }
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Disabled
}
exit 0
