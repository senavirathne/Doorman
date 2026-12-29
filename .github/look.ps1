# Only for a look: the network profile of a Wintun adapter, whether rules for private networks count there, and which group wins.
$ErrorActionPreference = 'Stop'
$curl = 'C:\Windows\System32\curl.exe'
New-Item -Force -ItemType Directory C:\look | Out-Null
'any', 'private', 'public' | ForEach-Object { Copy-Item $curl "C:\look\$_.exe" }
$block = @{ Direction = 'Outbound'; Action = 'Block' }
New-NetFirewallRule @block -DisplayName 'Look any' -Program C:\look\any.exe | Out-Null
New-NetFirewallRule @block -DisplayName 'Look private' -Program C:\look\private.exe -Profile Private | Out-Null
New-NetFirewallRule @block -DisplayName 'Look public' -Program C:\look\public.exe -Profile Public | Out-Null
Set-NetConnectionProfile -NetworkCategory Private
Set-Location trial
cargo build --release 2>&1 | Select-Object -Last 1
$kind = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'amd64' }
./get-wintun.ps1 $kind
$trial = (Resolve-Path target/release/doorman-trial.exe).Path
$world = Start-Process $trial 'world', 200, 5, 300 -PassThru -RedirectStandardOutput C:\look\world.txt
Start-Sleep 4
$doorman = Start-Process $trial 'run', '--only', '198.18.0.0/16', '--only', '2001:db8::/32', '--seconds', 200 -PassThru -RedirectStandardOutput C:\look\doorman.txt
Start-Sleep 6
Get-Content C:\look\doorman.txt | Select-Object -First 5
Get-NetConnectionProfile | Format-Table InterfaceAlias, Name, NetworkCategory, IPv4Connectivity
function Try-Site([string]$app, [string]$url) { $answer = & "C:\look\$app.exe" --silent --show-error --max-time 4 --output NUL --write-out '%{http_code}' $url 2>&1 | Out-String; "        $app -> ${url}: $($answer.Trim() -replace '\s+', ' ')" }
'== Through Doorman, while the real network is private'
'any', 'private', 'public' | ForEach-Object { Try-Site $_ 'http://198.18.0.10/' }
'== Past Doorman, over the real network'
'any', 'private', 'public' | ForEach-Object { Try-Site $_ 'http://example.com/' }
'== The filters of these rules now'
netsh.exe wfp show filters file=C:\look\filters.xml verbose=on | Out-Null
$all = [xml]('<all>' + ((Get-Content -Raw C:\look\filters.xml) -replace '<\?xml[^>]*\?>') + '</all>')
$all.SelectNodes('//filters/item') | Where-Object { $_.layerKey -match 'ALE_AUTH_CONNECT_V4' -and $_.displayData.name -match '^Look' } | ForEach-Object {
    "        $($_.displayData.name): $($_.action.type) $((@($_.filterCondition.item) | ForEach-Object { "$($_.fieldKey)=$($_.conditionValue.uint32)" }) -join ' ')"
}
Stop-Process $doorman, $world
