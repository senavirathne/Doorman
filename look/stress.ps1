# stress.ps1 <minutes>: starts and stops the firewall again and again, while apps connect.
param([double]$minutes)
$ErrorActionPreference = 'Continue'
$firewall = (Resolve-Path target/release/doorman.exe).Path
$rules = "$env:RUNNER_TEMP\doorman.rules"
Set-Content $rules 'allow * *', 'block C:\Windows\System32\ftp.exe *', 'block * ads*.example.com', 'slow * slow.test to 4 Mbit/s'
New-Service Doorman -BinaryPathName "`"$firewall`" --rules `"$rules`" run" -StartupType Manual | Out-Null
function Page { curl.exe --silent --show-error --max-time 8 --output NUL --write-out '%{http_code}' https://example.com 2>&1 | Out-String | ForEach-Object Trim }
Set-Content $env:HEARTBEAT 'begins'
$watchdog = Start-Process pwsh '-File look/watchdog.ps1 45' -PassThru -NoNewWindow
# Apps that connect all the time
$apps = 1..4 | ForEach-Object { Start-Job { while ($true) { curl.exe --silent --max-time 5 --output NUL https://example.com http://1.1.1.1 https://github.com; Start-Sleep -Milliseconds 50 } } }
$end, $cycle, $bad = (Get-Date).AddMinutes($minutes), 0, 0
while ((Get-Date) -lt $end -and -not $watchdog.HasExited) {
    $cycle++
    Set-Content $env:HEARTBEAT "cycle $cycle`: starts Doorman"
    & $firewall start
    if ($LASTEXITCODE) { "cycle $cycle`: start says $LASTEXITCODE"; $bad++ }
    Set-Content $env:HEARTBEAT "cycle $cycle`: loads a page with Doorman"
    $page = Page
    if ($page -ne '200') { "cycle $cycle`: with Doorman: $page"; $bad++ }
    if ($cycle % 3 -eq 0) { Start-Sleep 2 }
    Set-Content $env:HEARTBEAT "cycle $cycle`: stops Doorman"
    & $firewall quit
    if ($LASTEXITCODE) { "cycle $cycle`: quit says $LASTEXITCODE"; $bad++ }
    Set-Content $env:HEARTBEAT "cycle $cycle`: loads a page without Doorman"
    $page = Page
    if ($page -ne '200') { "cycle $cycle`: without Doorman: $page"; $bad++ }
}
"$cycle cycles, $bad problems, the watchdog has $(if ($watchdog.HasExited) { 'acted' } else { 'slept' })"
if (-not $watchdog.HasExited) { Stop-Process $watchdog }
$apps | Stop-Job
exit [int]($bad -gt 0 -or $watchdog.HasExited)
