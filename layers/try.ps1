$ErrorActionPreference = 'Continue'
$address = '1.1.1.1'
function Linux { (wsl.exe -d alpine wget -T 4 -q -O - "http://$address/" 2>&1 | Out-String) -match 'html|301|302|cloudflare' }
function Container { (docker.exe run --rm mcr.microsoft.com/windows/nanoserver:ltsc2025 curl.exe --silent --max-time 5 --head "http://$address/" 2>&1 | Out-String) -match 'HTTP/1' }
function Own { (curl.exe --silent --max-time 4 --head "http://$address/" | Out-String) -match 'HTTP/1' }
"without a filter: own $(Own), Linux $(Linux), container $(Container)"
wsl.exe -d alpine wget -T 4 -O - "http://$address/" 2>&1 | Select-Object -First 5
Get-NetAdapter -IncludeHidden | Where-Object Status -eq Up | Format-Table Name, InterfaceDescription, ifIndex
Get-NetNat | Format-Table Name, InternalIPInterfaceAddressPrefix
foreach ($layer in 'connect', 'forward', 'forward-back', 'out-packet', 'out-transport', 'in-packet', 'in-transport', 'in-packet-back', 'in-transport-back') {
    $process = Start-Process layers/target/release/layers.exe $layer, $address, 25 -PassThru -NoNewWindow -RedirectStandardOutput layers/out.txt
    Start-Sleep 1
    "$($layer.PadRight(18)) own $(Own), Linux $(Linux), container $(Container)   $((Get-Content layers/out.txt) -join ' ')"
    Stop-Process $process -ErrorAction SilentlyContinue
    Start-Sleep 1
}
