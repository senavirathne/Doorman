$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

function Page($when) {
    $result = curl.exe --silent --show-error --ipv4 --output NUL --connect-timeout 8 --max-time 12 --write-out '%{http_code}, connected after %{time_connect} s, TLS after %{time_appconnect} s' https://example.com 2>&1 | Out-String
    "## $when`: $($result.Trim() -replace '\s+', ' ')"
}

function Adapters {
    Get-NetIPInterface -AddressFamily IPv4 | Format-Table ifIndex, InterfaceAlias, Forwarding, WeakHostSend, WeakHostReceive, ConnectionState | Out-String -Width 150
}

$main = (Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1).InterfaceAlias
Page 'as it is'
New-VMSwitch -Name Phone -SwitchType Internal | Out-Null
$private = 'vEthernet (Phone)'
if (-not (Get-NetAdapter $private -ErrorAction SilentlyContinue)) { $private = (Get-NetAdapter 'vEthernet*' | Select-Object -First 1).Name }
"shares $main with $private"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main $private 2>&1
Start-Sleep 5
Adapters
Get-NetIPAddress -AddressFamily IPv4 | Format-Table InterfaceAlias, IPAddress | Out-String
Page 'shared, without Doorman'
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *'
$log = "$env:RUNNER_TEMP\look.log"
$doorman = Start-Process target\debug\doorman.exe "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
    Start-Sleep 6
    Page 'shared, with Doorman'
    pktmon.exe filter remove | Out-Null
    pktmon.exe filter add doorman -i 10.255.77.1 | Out-Null
    pktmon.exe filter add web -p 443 -i 104.20.23.154 | Out-Null
    pktmon.exe filter add web2 -p 443 -i 172.66.147.243 | Out-Null
    pktmon.exe start --capture --pkt-size 100 --file-name C:\packets.etl | Out-Null
    $curl = Start-Process curl.exe '--silent --ipv4 --output NUL --connect-timeout 5 https://example.com' -PassThru -NoNewWindow
    Start-Sleep 2
    Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $curl.Id, $doorman.Id } | Format-Table LocalAddress, LocalPort, RemoteAddress, RemotePort, State, OwningProcess | Out-String -Width 150
    Start-Sleep 4
    pktmon.exe stop | Out-Null
    pktmon.exe etl2txt C:\packets.etl --out C:\packets.txt | Out-Null
    '-- packets'
    Get-Content C:\packets.txt | Where-Object { $_ -match '\S' } | Select-Object -First 70 | ForEach-Object { $_.Substring(0, [Math]::Min(230, $_.Length)) }
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Disabled
    Page 'shared, with Doorman, without forwarding on the main adapter'
    Set-NetIPInterface -InterfaceAlias $main -Forwarding Enabled
    Set-NetIPInterface -InterfaceAlias Doorman -Forwarding Enabled
    Page 'shared, with Doorman, whose adapter forwards too'
    Adapters
    '-- log'
    Get-Content $log | Select-Object -Last 30
} finally {
    Stop-Process $doorman
}
Start-Sleep 3
Page 'shared, after Doorman'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\share.ps1 $main $private off 2>&1
Page 'after all'
exit 0
