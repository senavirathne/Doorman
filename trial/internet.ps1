# internet.ps1: everything on this PC passes Doorman, also the connection to GitHub. Real apps ask for real sites.
. $PSScriptRoot/common.ps1
$edge = "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"

# Loads a page with Edge, the way that people do, but without a window.
function Get-Page([string]$address, [string[]]$options) {
    $file = "$out/edge-$([guid]::NewGuid().ToString('n').Substring(0, 6))"
    $words = @('--headless', '--disable-gpu', '--no-first-run', "--user-data-dir=$file", "--log-net-log=$file.json") + $options + '--dump-dom', $address
    Start-Process $edge $words -RedirectStandardOutput "$file.txt" -RedirectStandardError "$file-errors.txt" -Wait
    Get-Content "$file.txt" -Raw
}

# The sites of each connection that Edge has made, by its port on this PC and the server's address. Later connections can have the
# same ends again. Edge writes down itself what it does.
function Get-Truth {
    $truth = @{}
    foreach ($file in Get-ChildItem "$out/edge-*.json") {
        $log = Get-Content $file -Raw | ConvertFrom-Json -AsHashtable
        $type = $log.constants.logEventTypes
        $ends, $sites = @{}, @{}
        foreach ($event in $log.events) {
            $what = $event.params
            if ($event.type -eq $type.TCP_CONNECT -and $what.local_address) {
                $ends[$event.source.id] = "$($what.local_address -replace '.*:') $($what.remote_address)"
            } elseif ($event.type -eq $type.HTTP2_SESSION -and $what.host) {
                $sites[$event.source.id] = $what.host -replace ':443$'
            } elseif ($event.type -eq $type.HTTP2_SESSION_INITIALIZED -and $ends[$what.source_dependency.id]) {
                $truth[$ends[$what.source_dependency.id]] += @($sites[$event.source.id])
            }
        }
    }
    $truth
}

# Right, wrong, or unknown?
function Get-Result([string]$says, [string[]]$is) {
    if ($says -eq '?') { 'unknown' } elseif ($is -contains $says) { 'right' } else { Write-Host "        says $says, is $is"; 'wrong' }
}

function Show-Results([string]$what, [object[]]$results, [string]$witness) {
    $right, $wrong, $unknown = 'right', 'wrong', 'unknown' | ForEach-Object { $one = $_; @($results | Where-Object { $_ -eq $one }).Count }
    Check "$what of $($results.Count) connections, compared with ${witness}: $right right, $wrong wrong, $unknown unknown" { $right -gt 0 -and $wrong -eq 0 }
}

function Test-InLog([string]$app, [string]$site) {
    [bool](Get-Log | Select-String "^tcp\t[^\t]*$([regex]::Escape($app))\t[^\t]*\t$([regex]::Escape($site))\t")
}

Write-Host "Way to the internet before: $((Find-NetRoute -RemoteIPAddress 8.8.8.8 | Select-Object -Last 1).InterfaceAlias)"
$doorman = Start-Trial doorman 'run', '--refuse-quic', '--block-site', 'blocked.example.com', '--block-site', 'neverssl.com', '--seconds', 420
Write-Host "Way to the internet now: $((Find-NetRoute -RemoteIPAddress 8.8.8.8 | Select-Object -Last 1).InterfaceAlias)"

Write-Host '== Apps'
Check 'curl' { (& $curl --silent --show-error --max-time 20 https://example.com/) -match 'Example Domain' }
Check 'PowerShell' { (Invoke-WebRequest https://www.wikipedia.org/ -TimeoutSec 20).StatusCode -eq 200 }
Check 'Git' { (git ls-remote https://github.com/senavirathne/Doorman.git HEAD) -match '^[0-9a-f]{40}\s+HEAD' }
Check 'Node' { (node -e "fetch('https://registry.npmjs.org/').then(it => console.log('status', it.status))") -match 'status 200' }
Check 'Python' { (python -c "import urllib.request as it; print('status', it.urlopen('https://pypi.org/simple/pip/').status)") -match 'status 200' }
Check 'Edge' { (Get-Page https://www.rust-lang.org/) -match 'Rust' }
$file = "$out/Doorman.pkg"
& $curl --silent --location --output $file https://github.com/senavirathne/Doorman/releases/download/v0.7.6/Doorman.pkg
Check 'a file of 8 MB arrives unchanged' { (Get-FileHash $file).Hash -eq 'b13e8b84766c200a44d69a8a7b3671d4468b4868325251e288c91d4ac9bbc162' }
Check 'a blocked site is out of reach' { (& $curl --silent --show-error --max-time 10 http://neverssl.com/ 2>&1) -match 'reset|Recv failure' }

Write-Host '== What Doorman knows about them'
Start-Sleep 6
foreach ($pair in @(@('curl.exe', 'example.com'), @('pwsh.exe', 'www.wikipedia.org'), @('node.exe', 'registry.npmjs.org'), @('python.exe', 'pypi.org'), @('msedge.exe', 'www.rust-lang.org'), @('curl.exe', 'neverssl.com'))) {
    Check "$($pair[0]) at $($pair[1])" { Test-InLog $pair[0] $pair[1] }
}

Write-Host '== QUIC (HTTP/3), which Doorman refuses here'
$watch = [Diagnostics.Stopwatch]::StartNew()
Check 'a site that prefers QUIC still loads' { (Get-Page https://cloudflare-quic.com/) -match 'QUIC' }
Write-Host "        after $([int]$watch.ElapsedMilliseconds) ms"

Write-Host '== Encrypted names (ECH), with encrypted questions for addresses (DoH)'
$policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge'
New-Item $policy -Force | Out-Null
Set-ItemProperty $policy DnsOverHttpsMode secure
Set-ItemProperty $policy DnsOverHttpsTemplates 'https://cloudflare-dns.com/dns-query'
Set-ItemProperty $policy EncryptedClientHelloEnabled 1 -Type DWord
Check 'Edge asks for addresses in secret' { (Get-Page https://www.kernel.org/) -match 'Linux' }
$page = Get-Page https://crypto.cloudflare.com/cdn-cgi/trace
Write-Host "        Edge says: $(($page -split "`r?`n" | Select-String '^(sni|http|tls)=') -join ', ')"
Start-Sleep 6
Check 'Doorman still knows the site' { Test-InLog msedge.exe www.kernel.org }
Check 'Doorman takes an encrypted name for unknown' { [bool](Get-Log | Select-String 'msedge\.exe\t[^\t]*\t\?\t[^\t]*:443\t') }
Write-Host "        Doorman says: $((Get-Log | Select-String 'msedge.exe\t.*(cloudflare|ech)' | ForEach-Object { ($_ -split "`t")[3] } | Sort-Object -Unique) -join ', ')"
Remove-Item $policy -Recurse

Write-Host '== What Windows thinks of the network'
Get-NetConnectionProfile | Format-Table InterfaceAlias, NetworkCategory, IPv4Connectivity, IPv6Connectivity -AutoSize | Out-String | Write-Host

Check 'Doorman still runs' { -not $doorman.HasExited }
Check 'Doorman ends' { Stop-Doorman $doorman; $doorman.ExitCode -eq 0 }
Check 'the internet works as before' { (& $curl --silent --max-time 20 https://example.com/) -match 'Example Domain' }
Copy-Item "$out/doorman.txt" "$out/first.txt"

Write-Host '== QUIC, which passes Doorman here'
$doorman = Start-Trial doorman 'run', '--seconds', 100
Check 'a site loads over QUIC alone' { (Get-Page https://cloudflare-quic.com/ '--origin-to-force-quic-on=cloudflare-quic.com:443', '--enable-quic') -match 'QUIC' }
Stop-Doorman $doorman
Get-Log | Select-String '^udp.*:443\t' | ForEach-Object { Write-Host "        $_" }
Copy-Item "$out/first.txt" "$out/doorman.txt"

Write-Host '== All connections'
$lines = Get-Log | Select-String '^tcp' | ForEach-Object { , ($_.Line -split "`t") }
$sites = $lines | Where-Object { $_[4] -match ':(443|80)$' }
# Without the drive, which Windows' own events write in another way.
Show-Results 'Apps' @($lines | Where-Object { $_[2] -ne '?' } | ForEach-Object { Get-Result ($_[1] -replace '^.:') ($_[2] -replace '^\\device\\[^\\]+') }) "Windows' own events"
$truth = Get-Truth
$known = $lines | Where-Object { $_[1] -match 'msedge' } | ForEach-Object { @{ says = $_[3]; is = $truth["$($_[-1] -replace 'from port ') $($_[4])"] } } | Where-Object is
Show-Results 'Sites' @($known | ForEach-Object { Get-Result $_.says $_.is }) "Edge's own log"
Write-Host "$($lines.Count) connections. App known from the table: $(@($lines | Where-Object { $_[1] -ne '?' }).Count), from the filter's events: $(@($lines | Where-Object { $_[2] -ne '?' }).Count)"
Write-Host "$($sites.Count) of them to web sites, name known: $(@($sites | Where-Object { $_[3] -ne '?' }).Count)"
$quic = @(Get-Log | Select-String '^udp.*:443\trefused')
Write-Host "QUIC refused $($quic.Count) times, such as: $($quic | Select-Object -First 1)"
$delays = @($lines | ForEach-Object { if ($_[9] -match 'after (\d+) ms') { [int]$Matches[1] } } | Sort-Object)
if ($delays) { Write-Host "The events came after $($delays[0]) to $($delays[-1]) ms, half of them after $($delays[[int]($delays.Count / 2)]) ms or more" }
Get-Log | Where-Object { $_ -notmatch 'WindowsAzure' } | ForEach-Object { $_ -replace '\t\\device[^\t]*' -replace 'C:\\Program Files[^\t]*\\' } | Write-Host
exit $script:failed
