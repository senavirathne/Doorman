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

function Show($items) {
    foreach ($item in $items) {
        $action = "$($item.action.type)" -replace 'FWP_ACTION_'
        $flags = (@($item.flags.item) -join ' ') -replace 'FWPM_FILTER_FLAG_'
        "#### $($item.displayData.name) | $("$($item.layerKey)" -replace '.*_') $("$($item.subLayerKey)" -replace '.*MPSSVC_') | $action $($item.action.filterType) | weight $($item.effectiveWeight.uint64) | $flags"
        foreach ($condition in $item.filterCondition.item) {
            $value = $condition.conditionValue
            $text = if ($value.byteBlob) { $value.byteBlob.asString -replace '\.(.)', '$1' } else { ($value.ChildNodes | Where-Object Name -ne 'type' | ForEach-Object InnerText) -join ' ' }
            "        $("$($condition.fieldKey)" -replace 'FWPM_CONDITION_') $("$($condition.matchType)" -replace 'FWP_MATCH_') $text".Substring(0, [math]::Min(230, "        $("$($condition.fieldKey)" -replace 'FWPM_CONDITION_') $("$($condition.matchType)" -replace 'FWP_MATCH_') $text".Length))
        }
    }
}
function Get-Filters {
    netsh.exe wfp show filters file=C:\look\filters.xml verbose=on | Out-Null
    (Read-Xml C:\look\filters.xml).SelectNodes('//filters/item') | Where-Object { $_.layerKey -match 'ALE_AUTH_CONNECT_V[46]' }
}
'== What Windows'' own firewall has now, for IPv4'
Show (Get-Filters | Where-Object { $_.layerKey -match 'V4$' -and $_.subLayerKey -match 'MPSSVC_WF|ISOLATION|QUARANTINE' })
'== The same if it blocks by default (some rules of Windows itself appear)'
Set-NetFirewallProfile -Profile Public, Private -DefaultOutboundAction Block
Start-Sleep 1
$blocked = Get-Filters
Set-NetFirewallProfile -Profile Public, Private -DefaultOutboundAction Allow
$wf = $blocked | Where-Object { $_.layerKey -match 'V4$' -and $_.subLayerKey -match 'MPSSVC_WF' }
"$($wf.Count) filters"
$wf | Group-Object { "$($_.action.type)" } | ForEach-Object { '{0,5}  {1}' -f $_.Count, $_.Name }
Show ($wf | Sort-Object { [uint64]$_.effectiveWeight.uint64 } | Select-Object -First 3)
Show ($wf | Where-Object { $_.displayData.name -match '^Look' -or $_.action.type -match 'CALLOUT' })
Show ($wf | Sort-Object { [uint64]$_.effectiveWeight.uint64 } -Descending | Select-Object -First 12)
'== A second network that is private'
$other = Get-NetAdapter | Where-Object Status -ne 'Up' | Select-Object -First 1
Get-NetAdapter | Format-Table Name, Status, InterfaceDescription, InterfaceType
Set-NetConnectionProfile -NetworkCategory Private
Start-Sleep 1
Show (Get-Filters | Where-Object { $_.layerKey -match 'V4$' -and $_.displayData.name -match '^Look' })
