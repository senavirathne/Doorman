# Only for a look: which filters decide about new connections on this Windows, and how the rules of its own firewall become filters.
$ErrorActionPreference = 'Stop'
New-Item -Force -ItemType Directory C:\look | Out-Null
'any', 'private', 'exact', 'allowed' | ForEach-Object { Copy-Item C:\Windows\System32\curl.exe "C:\look\$_.exe" }
$block = @{ Direction = 'Outbound'; Action = 'Block' }
New-NetFirewallRule @block -DisplayName 'Look any' -Program C:\look\any.exe | Out-Null
New-NetFirewallRule @block -DisplayName 'Look private' -Program C:\look\private.exe -Profile Private | Out-Null
New-NetFirewallRule @block -DisplayName 'Look exact' -Program C:\look\exact.exe -Protocol TCP -RemotePort 443 -RemoteAddress 203.0.113.0/24, 2001:db8::/32 | Out-Null
New-NetFirewallRule @block -DisplayName 'Look service' -Program C:\Windows\System32\svchost.exe -Service wisvc | Out-Null
New-NetFirewallRule @block -DisplayName 'Look wifi' -Program C:\look\any.exe -InterfaceType Wireless | Out-Null
New-NetFirewallRule -Direction Outbound -Action Allow -DisplayName 'Look allowed' -Program C:\look\allowed.exe | Out-Null
Set-NetFirewallProfile -Profile Domain -DefaultOutboundAction Block  # this machine is in no domain
Start-Sleep 2
netsh.exe wfp show filters file=C:\look\filters.xml verbose=on | Out-Null
netsh.exe wfp show state file=C:\look\state.xml | Out-Null
Get-NetConnectionProfile | Format-Table InterfaceAlias, NetworkCategory
function Read-Xml([string]$file) { [xml]('<all>' + ((Get-Content -Raw $file) -replace '<\?xml[^>]*\?>') + '</all>') }
$all = Read-Xml C:\look\filters.xml
$state = Read-Xml C:\look\state.xml
$groups = @{}
$state.SelectNodes('//subLayerKey/..') | Where-Object { $_.weight -and $_.displayData } | ForEach-Object { $groups["$($_.subLayerKey)"] = "$($_.displayData.name) [$($_.weight.InnerText ?? $_.weight)]" }
$items = $all.SelectNodes('//filters/item') | Where-Object { $_.layerKey -match 'ALE_AUTH_CONNECT_V[46]' }
"$($items.Count) filters decide about new connections, of $($all.SelectNodes('//filters/item').Count)"
$items | Group-Object { "$($_.layerKey) | $($_.subLayerKey) $($groups["$($_.subLayerKey)"]) | $($_.action.type)" } | Sort-Object Name | ForEach-Object { '{0,5}  {1}' -f $_.Count, $_.Name }
''
'Conditions:'
$items | ForEach-Object { $_.filterCondition.item | ForEach-Object { "$($_.fieldKey) $($_.matchType) $($_.conditionValue.type)" } } | Group-Object | Sort-Object Count -Descending | ForEach-Object { '{0,5}  {1}' -f $_.Count, $_.Name }
''
'Flags:'
$items | ForEach-Object { @($_.flags.item) -join '+' } | Group-Object | ForEach-Object { '{0,5}  {1}' -f $_.Count, $_.Name }
''
'Providers:'
$items | Group-Object { "$($_.providerKey)" } | ForEach-Object { '{0,5}  {1}' -f $_.Count, $_.Name }
''
$items | Where-Object { $_.displayData.name -match '^Look' -or $_.action.type -match 'CALLOUT' -or ($_.action.type -match 'BLOCK' -and $_.filterCondition.numItems -le 1) } | Select-Object -First 45 | ForEach-Object { "#### $($_.displayData.name)"; $_.OuterXml -replace '><', ">`n<" -split "`n" | Where-Object { $_ -notmatch '^</|asByteBlob|<data>|filterId|displayData|<name>|<description>' } | ForEach-Object { "    $_" } | Select-Object -First 60 }
