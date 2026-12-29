# identify.ps1: are the app and the site of each connection right, wrong or unknown? The apps say themselves what is true.
. $PSScriptRoot/common.ps1
$world = Start-Trial world 'world', 200, 5, 600
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 400)

# Compares the log with the truth, which has the app and the site for each port of this PC. A site is '?' if there is none.
function Compare-Truth([string]$what, [hashtable]$truth, [string]$protocol = 'tcp') {
    Start-Sleep 7 # the log waits for Windows' own events
    $found = @{}
    foreach ($line in Get-Log | Select-String "^$protocol`t") {
        $words = $line.Line -split "`t"
        $port = [int]($words[-1] -replace 'from port ')
        if ($truth[$port]) { $found[$port] = @{ app = $words[1]; site = $words[3] } }
    }
    foreach ($kind in $truth.Values[0].Keys | Sort-Object) {
        $right = $wrong = $unknown = 0
        foreach ($port in $truth.Keys) {
            $is, $says = $truth[$port].$kind, $found[$port].$kind
            if ($says -eq $is) { $right++ } elseif ($null -eq $says -or $says -eq '?') { $unknown++ } else { $wrong++; Write-Host "        says $says, is $is" }
        }
        Check "${what}: ${kind}s of $($truth.Count) connections: $right right, $wrong wrong, $unknown unknown" { $right -gt 0 -and $wrong -eq 0 -and $unknown -le $truth.Count / 100 }
    }
}

# Twelve apps at once, with 25 sites each. As on the internet, many sites have the same address.
$apps = 1..12 | ForEach-Object { Copy-Item $curl "$out/app-$_.exe" -Force; (Resolve-Path "$out/app-$_.exe").Path }
function Test-Apps([string]$what, [string]$scheme, [string[]]$addresses) {
    $port = if ($scheme -eq 'https') { 443 } else { 80 }
    $started = foreach ($app in $apps) {
        $name = [IO.Path]::GetFileNameWithoutExtension($app)
        $options = foreach ($number in 1..25) {
            $site = "site-$number.$name.$scheme.test"
            "url = `"${scheme}://$site/`"", 'output = "NUL"', "resolve = `"${site}:${port}:$($addresses[$number % $addresses.Count])`""
        }
        Set-Content "$out/$name.cfg" $options
        Start-Process $app '--parallel', '--parallel-immediate', '--silent', '--max-time', 3, '--write-out', '%{local_port}\t%{url}\n', '--config', "$out/$name.cfg" -RedirectStandardOutput "$out/$name.txt" -PassThru -NoNewWindow
    }
    $started | Wait-Process -Timeout 60
    $truth = @{}
    foreach ($app in $apps) {
        foreach ($line in Get-Content "$out/$([IO.Path]::GetFileNameWithoutExtension($app)).txt") {
            $port, $address = $line -split "`t"
            $truth[[int]$port] = @{ app = $app; site = ([uri]$address).Host }
        }
    }
    Compare-Truth $what $truth
}

Write-Host '== Twelve apps at once, 25 sites each'
$ipv4, $ipv6 = @('198.18.0.10', '198.18.0.11', '198.18.0.12'), @('[2001:db8::10]', '[2001:db8::11]', '[2001:db8::12]')
Test-Apps 'HTTP over IPv4' http $ipv4
Test-Apps 'HTTP over IPv6' http $ipv6
Test-Apps 'HTTPS over IPv4' https $ipv4
Test-Apps 'HTTPS over IPv6' https $ipv6

Write-Host '== Three hundred programs that send something and quit at once'
& $trial quick 198.18.0.10 300
Start-Sleep 7
$quick = @(Get-Log | Select-String 'quick\.test' | ForEach-Object { ($_.Line -split "`t")[1] })
$right = @($quick | Where-Object { $_ -match 'doorman-trial\.exe$' }).Count
$unknown = @($quick | Where-Object { $_ -eq '?' }).Count
Check "apps of $($quick.Count) connections: $right right, $($quick.Count - $right - $unknown) wrong, $unknown unknown" { $quick.Count -ge 295 -and $right -eq $quick.Count }

Write-Host '== Calls and games'
$truth = @{}
foreach ($number in 1..6) {
    $app = "$out/call-$number.exe"
    Copy-Item $trial $app -Force
    foreach ($port in & $app call $(if ($number % 2) { '198.18.0.10' } else { '2001:db8::10' }) 20) { $truth[[int]$port] = @{ app = (Resolve-Path $app).Path } }
}
Stop-Doorman $doorman # so that it tells about those that aren't over yet
Compare-Truth 'calls' $truth udp

$world.Kill()
exit $script:failed
