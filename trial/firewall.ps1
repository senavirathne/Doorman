# firewall.ps1: whatever decides about a connection without Doorman has to decide the same with it: the rules of Windows' own
# firewall for each kind of network, the kill switch of a VPN, and other firewalls.
. $PSScriptRoot/common.ps1
$network = 'Doorman test network'
$world = Start-Trial world 'world', 200, 5, 1200

# Each rule has an app of its own. Some of them make calls (UDP), and all others load a site.
$apps = [ordered]@{}
function Add-App([string]$name, [hashtable]$rule) {
    Copy-Item $(if ($name -match 'calls$') { $trial } else { $curl }) "$out/$name.exe" -Force
    $apps[$name] = (Resolve-Path "$out/$name.exe").Path
    if ($rule) { New-NetFirewallRule -DisplayName "Trial: $name" -Direction Outbound -Program $apps[$name] @rule | Out-Null }
}
Add-App 'free'
Add-App 'blocked' @{ Action = 'Block' }
Add-App 'blocked in private networks' @{ Action = 'Block'; Profile = 'Private' }
Add-App 'blocked in public networks' @{ Action = 'Block'; Profile = 'Public' }
Add-App 'blocked at an address' @{ Action = 'Block'; RemoteAddress = '198.18.0.10' }
Add-App 'blocked over IPv6' @{ Action = 'Block'; RemoteAddress = '2001:db8::/32' }
Add-App 'blocked at port 80' @{ Action = 'Block'; Protocol = 'TCP'; RemotePort = 80 }
Add-App 'blocked at port 443' @{ Action = 'Block'; Protocol = 'TCP'; RemotePort = 443 }
Add-App 'blocked over Wi-Fi' @{ Action = 'Block'; InterfaceType = 'Wireless' }
Add-App 'free, calls'
Add-App 'blocked, calls' @{ Action = 'Block' }
Add-App 'blocked over UDP, calls' @{ Action = 'Block'; Protocol = 'UDP' }
Add-App 'blocked at port 7, calls' @{ Action = 'Block'; Protocol = 'UDP'; RemotePort = 7 }
Add-App 'blocked over TCP, calls' @{ Action = 'Block'; Protocol = 'TCP' }
Add-App 'allowed over UDP, calls' @{ Action = 'Allow'; Protocol = 'UDP' }
Add-App 'allowed' @{ Action = 'Allow' }
# Windows runs the apps from its store like this.
$apps['from the store'] = $trial, 'contained', 'internet', $curl
$apps['from the store, may not use the internet'] = $trial, 'contained', 'nothing', $curl
# Doorman's installer makes such a rule. It counts where everything else is blocked.
New-NetFirewallRule -DisplayName 'Trial: Doorman' -Direction Outbound -Program (Resolve-Path $trial).Path -Action Allow | Out-Null

function Test-App([string]$name, [string]$address = '198.18.0.10') {
    if ($name -match 'calls$') {
        $null = & $apps[$name] answers ($address -replace '[\[\]]') 0.2 2>&1
        return $LASTEXITCODE -eq 0
    }
    $program = @($apps[$name])[0]
    $words = @($apps[$name] | Select-Object -Skip 1)
    [bool]((& $program @words --silent --show-error --max-time 5 --resolve "open.test:80:$address" http://open.test/ 2>&1) -match 'This is open')
}

# Where each app gets, one digit for each address.
function Get-Answers {
    foreach ($name in $apps.Keys) {
        $reached = foreach ($address in '198.18.0.10', '198.18.0.11', '[2001:db8::10]') { [int](Test-App $name $address) }
        "$(-join $reached)  $name"
    }
}

# Windows applies a change a moment after the command. An app that it is about shows when it counts.
function Set-Network([ValidateSet('Private', 'Public')][string]$kind) {
    Set-NetConnectionProfile -InterfaceAlias $network -NetworkCategory $kind
    if (-not (Wait-Until 10 { -not (Test-App "blocked in $($kind.ToLower()) networks") })) { throw "The network isn't $kind" }
}

# Only for private networks. GitHub's own connection is a public one.
function Set-Default([ValidateSet('Allow', 'Block')][string]$action) {
    Set-NetFirewallProfile -Profile Private -DefaultOutboundAction $action
    if (-not (Wait-Until 10 { (Test-App 'free') -eq ($action -eq 'Allow') })) { throw "The default isn't $action" }
}

function Start-Doorman { Start-Trial doorman (@('run') + $scope + '--seconds', 300) }

function Compare-Answers([string]$when) {
    $without = Get-Answers
    $doorman = Start-Doorman
    $with = Get-Answers
    Check "${when}: each app gets to the same places as without Doorman ($(@($without -match '^111').Count) of $($apps.Count) get everywhere)" { "$with" -eq "$without" }
    if ("$with" -ne "$without") {
        Compare-Object $without $with | ForEach-Object { Write-Host "        $(if ($_.SideIndicator -eq '<=') { 'without' } else { 'with   ' })  $($_.InputObject)" }
        # Who blocks, and in which order Windows asks.
        $watch = Start-Trial watch 'filter', '--watch', '--seconds', 3
        $null = Get-Answers
        $null = $watch.WaitForExit(8000)
        Get-Content "$out/watch.txt" | Select-String '^blocked' | ForEach-Object { "        $(($_ -split "`t")[1] -replace '.*\\') $(($_ -split "`t")[4..5] -join ' ')" } | Sort-Object -Unique | Select-Object -First 12 | Write-Host
        Get-Log | Select-String '^rules of others' | Select-Object -Last 1 | ForEach-Object { "        $_" } | Write-Host
        & $trial groups | ForEach-Object { "        $_" } | Write-Host
    }
    Stop-Doorman $doorman
}

Write-Host "== The rules of Windows' own firewall"
foreach ($kind in 'Public', 'Private') {
    Set-Network $kind
    Compare-Answers "in a $($kind.ToLower()) network"
}
Set-Default Block
Compare-Answers 'if it blocks everything that no rule allows'
Set-Default Allow

Write-Host '== The filters of others'
$everything = '--block-to', '198.18.0.0/15', '--block-to', '2001:db8::/32', '--seconds', 300
$others = [ordered]@{
    'with the kill switch of a VPN that is on' = '--permit-through', $network
    'with the kill switch of a VPN that is off' = @()
    'with a firewall that only lets chosen apps through' = '--permit-app', $apps['free'], '--permit-app', $apps['blocked'], '--permit-app', $apps['free, calls'], '--permit-app', (Resolve-Path $trial).Path
}
foreach ($when in $others.Keys) {
    $filter = Start-Trial filter (@('filter') + $others[$when] + $everything)
    Compare-Answers $when
    if ($when -match 'is on$') {
        Set-Default Block
        Compare-Answers 'the same if Windows blocks everything that no rule allows'
        Set-Default Allow
    }
    $filter.Kill()
    $filter.WaitForExit()
}

Write-Host '== Changes while Doorman runs'
$doorman = Start-Doorman
function Measure-Change([string]$what, [scriptblock]$change, [scriptblock]$isDone) {
    & $change
    $start = Get-Date
    Check $what { Wait-Until 5 $isDone }
    Write-Host "        after $([int]((Get-Date) - $start).TotalMilliseconds) ms"
}
$new = @{ DisplayName = 'Trial: new'; Direction = 'Outbound'; Action = 'Block'; Program = $apps['free'] }
Check 'an app without a rule gets through' { Test-App 'free' }
Measure-Change 'a new rule blocks it' { New-NetFirewallRule @new | Out-Null } { -not (Test-App 'free') }
Measure-Change 'without the rule, it gets through again' { Remove-NetFirewallRule -DisplayName 'Trial: new' } { Test-App 'free' }
Measure-Change 'in a public network, the rules for that count' { Set-NetConnectionProfile -InterfaceAlias $network -NetworkCategory Public } { -not (Test-App 'blocked in public networks') }
Check 'and those for private networks no longer do' { Wait-Until 5 { Test-App 'blocked in private networks' } }
$filter = Start-Trial filter (@('filter') + $others[0] + $everything)
Check 'the kill switch of a VPN goes on: apps still get through' { Wait-Until 5 { Test-App 'free' } }
Check "an app that Windows' own firewall blocks doesn't" { -not (Test-App 'blocked') }
Measure-Change 'a new rule blocks an app now, too' { New-NetFirewallRule @new | Out-Null } { -not (Test-App 'free') }
Remove-NetFirewallRule -DisplayName 'Trial: new'
$filter.Kill()
$filter.WaitForExit()
Check 'the kill switch goes off: apps get through' { Wait-Until 5 { Test-App 'free' } }
Check "an app that Windows' own firewall blocks doesn't" { -not (Test-App 'blocked') }
Stop-Doorman $doorman

Write-Host '== Open connections during such changes'
# A download and an upload of the same app, while others get rules and the network becomes another kind. Both only end because
# their time is over (28).
$upload = "$out/upload.bin"
$file = [IO.File]::Create($upload)
$file.SetLength(1GB)
$file.Dispose()
function Get-Ends {
    $words = '--silent', '--max-time', 14, '--output', 'NUL', '--resolve', 'open.test:80:198.18.0.10'
    $programs = @(
        Start-Process $apps['free'] ($words + 'http://open.test/download') -PassThru -NoNewWindow
        Start-Process $apps['free'] ($words + '--upload-file', $upload, 'http://open.test/upload') -PassThru -NoNewWindow
    )
    $null = $programs.Handle
    Start-Sleep 2
    foreach ($round in 1..3) {
        New-NetFirewallRule -DisplayName 'Trial: other' -Direction Outbound -Action Block -Program 'C:\other.exe' | Out-Null
        Set-NetConnectionProfile -InterfaceAlias $network -NetworkCategory $(if ($round % 2) { 'Public' } else { 'Private' })
        Start-Sleep 1
        Remove-NetFirewallRule -DisplayName 'Trial: other'
        Start-Sleep 1
    }
    $programs | ForEach-Object { $_.WaitForExit(); $_.ExitCode }
}
$ends = Get-Ends
Write-Host "        without Doorman: $ends"
$doorman = Start-Doorman
$ends = Get-Ends
Check "with Doorman, they stay open: $ends" { "$ends" -eq '28 28' }
Get-Log | Select-String '^(rules|network|problem)' | ForEach-Object { Write-Host "        $_" }
Stop-Doorman $doorman

Write-Host "== Three thousand more rules in Windows' own firewall, and a list of 20,000 blocked addresses"
Set-Network Private
$policy = New-Object -ComObject HNetCfg.FwPolicy2
$outward, $block, $allow = 2, 0, 1
foreach ($number in 1..3000) {
    $rule = New-Object -ComObject HNetCfg.FWRule
    $rule.Name, $rule.ApplicationName, $rule.Direction = "Trial: many $number", "C:\many\$number.exe", $outward
    $rule.Action, $rule.Enabled = $(if ($number % 2) { $block } else { $allow }), $true
    $policy.Rules.Add($rule)
}
foreach ($number in 0..19) {
    $rule = New-Object -ComObject HNetCfg.FWRule
    $rule.Name, $rule.Direction, $rule.Action, $rule.Enabled = "Trial: list $number", $outward, $block, $true
    $rule.RemoteAddresses = (0..999 | ForEach-Object { "198.19.$($number * 4 + [Math]::Floor($_ / 250)).$($_ % 250 + 1)" }) -join ','
    $policy.Rules.Add($rule)
}
$doorman = Start-Doorman
Write-Host "        $((Get-Log | Select-String '^ready').Line)"
Check 'no app gets to an address of the list' { -not (Test-App 'allowed' '198.19.79.250') -and -not (Test-App 'free' '198.19.0.1') }
Check 'the address after it answers' { Test-App 'free' '198.19.80.1' }
Measure-Change 'a new rule blocks an app' { New-NetFirewallRule @new | Out-Null } { -not (Test-App 'free') }
Measure-Change 'without the rule, it gets through again' { Remove-NetFirewallRule -DisplayName 'Trial: new' } { Test-App 'free' }
Measure-Change 'everything gets blocked that no rule allows' { Set-Default Block } { -not (Test-App 'free') }
Check 'an app with a rule still gets through' { Wait-Until 5 { Test-App 'allowed' } }
Start-Sleep 3
Get-Log | Select-String '^rules of others' | ForEach-Object { Write-Host "        $_" }

# Windows needs a while to remove thousands of filters. The network has to be back before that.
function Measure-End([string]$what, [scriptblock]$end) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    & $end
    $null = Wait-Until 60 { (& $apps['allowed'] --silent --max-time 1 --resolve open.test:80:198.18.0.10 http://open.test/) -match 'This is open' }
    $back = [int]$watch.ElapsedMilliseconds
    $null = $doorman.WaitForExit(60000)
    Check "${what}: apps get out after $back ms" { $back -lt 2000 }
    Write-Host "        everything is gone after $([int]$watch.ElapsedMilliseconds) ms"
}
Measure-End 'Doorman ends' { & $trial stop }
$doorman = Start-Doorman
Write-Host "        $((Get-Log | Select-String '^ready').Line)"
Measure-End 'Doorman crashes' { $doorman.Kill() }

$world.Kill()
exit $failed
