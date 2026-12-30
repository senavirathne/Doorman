$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$route = Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1
$main = $route.InterfaceAlias
netsh.exe interface ipv4 set global routepolicies=enabled store=active
New-VMSwitch -Name Phone -SwitchType Internal | Out-Null
$other = 'vEthernet (Phone)'
Start-Sleep 3
New-NetIPAddress -InterfaceAlias $other -IPAddress 192.168.137.1 -PrefixLength 24 | Out-Null
New-NetNeighbor -InterfaceAlias $other -IPAddress 192.168.137.77 -LinkLayerAddress 02-00-00-00-00-07 -State Permanent | Out-Null
Start-Sleep 4
# As for Doorman's adapter: a way for its own address, which nothing else takes
New-NetRoute 0.0.0.0/0 -InterfaceAlias $other -NextHop 192.168.137.77 -RouteMetric 9999 -PolicyStore ActiveStore | Out-Null
Set-NetIPInterface -InterfaceAlias $main -Forwarding Enabled
Start-Sleep 1
$count = { (Get-NetAdapterStatistics $other).SentUnicastPackets }
$before = & $count
'## the card forwards, the routes lead over it, and a policy leads to the other adapter'
look\target\release\look.exe $other 192.168.137.77 192.168.137.1
"packets to the other adapter: $((& $count) - $before)"
Set-NetIPInterface -InterfaceAlias $main -Forwarding Disabled
exit 0
