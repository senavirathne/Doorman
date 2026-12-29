$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$env:WSL_UTF8 = '1'
curl.exe --silent --show-error --fail --location --output alpine.tar.gz https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.0-x86_64.tar.gz
wsl.exe --import alpine C:\alpine alpine.tar.gz --version 2
Set-Content "$env:USERPROFILE\.wslconfig" "[wsl2]`nnetworkingMode=mirrored"
wsl.exe --shutdown
Start-Sleep 3

function Look($when) {
    "`n=================== $when"
    wsl.exe -d alpine -- sh -c 'cat /etc/resolv.conf; ip -4 addr | grep inet; ip route; wget -S -O /dev/null -T 10 http://1.1.1.1 2>&1 | head -3; wget -S -O /dev/null -T 10 http://example.com 2>&1 | head -3; echo; echo "over UDP, a name server says:"; nslookup example.org 1.1.1.1 2>&1 | tail -4' 2>&1
}

Look 'without Doorman'
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *', 'block * example.com'
$log = "$env:RUNNER_TEMP\look.log"
$doorman = Start-Process target\debug\doorman.exe "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
    Start-Sleep 5
    Look 'with Doorman, which blocks example.com, in the WSL from before'
    Get-Content $log | Select-Object -Last 12
    '--- from now on'; $lines = (Get-Content $log).Count
    wsl.exe --shutdown
    Start-Sleep 3
    Look 'the same in a WSL that has started again'
    Get-Content $log | Select-Object -Skip $lines
    netsh.exe wfp show netevents file=C:\drops.xml timewindow=60 | Out-Null
    [xml]$events = Get-Content C:\drops.xml -Raw
    $events.netEvents.item | Where-Object { $_.type -like '*DROP*' } | ForEach-Object {
        $h = $_.header
        "$($_.type) protocol $($h.ipProtocol) $($h.localAddrV4):$($h.localPort) - $($h.remoteAddrV4):$($h.remotePort) filter $($_.classifyDrop.filterId) layer $($_.classifyDrop.layerId)"
    } | Group-Object | Sort-Object Count -Descending | Select-Object -First 12 | ForEach-Object { "$($_.Count) x $($_.Name)" }
} finally {
    Stop-Process $doorman
}
Start-Sleep 3
Look 'after Doorman'
exit 0
