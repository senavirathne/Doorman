$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$image = 'mcr.microsoft.com/windows/nanoserver:ltsc2025'
docker pull --quiet $image
$env:WSL_UTF8 = '1'
wsl.exe --version
curl.exe --silent --show-error --fail --location --output alpine.tar.gz https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.0-x86_64.tar.gz
wsl.exe --import alpine C:\alpine alpine.tar.gz --version 2

function Drops {
    netsh.exe wfp show netevents file=C:\drops.xml timewindow=40 | Out-Null
    [xml]$events = Get-Content C:\drops.xml -Raw
    $events.netEvents.item | Where-Object { $_.type -like '*DROP*' } | ForEach-Object {
        $h = $_.header
        "$($_.type) protocol $($h.ipProtocol) $($h.localAddrV4):$($h.localPort) - $($h.remoteAddrV4):$($h.remotePort) $($h.appId.asString) filter $($_.classifyDrop.filterId) layer $($_.classifyDrop.layerId)"
    } | Group-Object | Sort-Object Count -Descending | Select-Object -First 20 | ForEach-Object { "$($_.Count) x $($_.Name)" }
}

function Look($when) {
    "`n=================== $when"
    Get-NetIPInterface -AddressFamily IPv4 | Format-Table ifIndex, InterfaceAlias, Forwarding, WeakHostSend, WeakHostReceive, InterfaceMetric, NlMtu, ConnectionState | Out-String -Width 170
    Get-NetRoute -AddressFamily IPv4 | Where-Object DestinationPrefix -notmatch '^(127|224|255)' | Format-Table ifIndex, InterfaceAlias, DestinationPrefix, NextHop, RouteMetric | Out-String -Width 170
    Get-DnsClientServerAddress -AddressFamily IPv4 | Where-Object ServerAddresses | Format-Table InterfaceAlias, ServerAddresses | Out-String -Width 170
    pktmon.exe start --capture --counters-only | Out-Null
    '--- container'
    docker run --rm $image cmd /c "ipconfig /all & curl.exe -sS -m 10 -o NUL -w by-address:%{http_code} http://1.1.1.1 & echo. & curl.exe -sS -m 10 -o NUL -w by-name:%{http_code} https://example.com" 2>&1
    "`n--- WSL"
    wsl.exe -d alpine -- sh -c 'cat /etc/resolv.conf; ip route; wget -S -O /dev/null -T 10 http://1.1.1.1 2>&1 | head -5; wget -S -O /dev/null -T 10 http://example.com 2>&1 | head -5' 2>&1
    '--- what Windows has dropped'
    pktmon.exe counters --type drop --drop-reason --include-hidden
    pktmon.exe stop | Out-Null
    Drops
}

Get-NetNat | Format-List Name, InternalIPInterfaceAddressPrefix, ExternalIPInterfaceAddressPrefix, Active
Look 'without Doorman'
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *'
$log = "$env:RUNNER_TEMP\look.log"
$doorman = Start-Process target\debug\doorman.exe "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
    Start-Sleep 5
    Look 'with Doorman'
    Get-Content $log; '--- from now on'; $lines = (Get-Content $log).Count
    Set-NetIPInterface -InterfaceAlias Doorman -Forwarding Enabled
    Look 'with Doorman, whose adapter forwards'
    Get-Content $log | Select-Object -Skip $lines
} finally {
    Stop-Process $doorman
}
Start-Sleep 3
Look 'after Doorman'
exit 0
