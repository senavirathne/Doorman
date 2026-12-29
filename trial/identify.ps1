# identify.ps1: are the app and the site of each connection right, wrong or unknown? The apps say themselves what is true.
. $PSScriptRoot/common.ps1
$world = Start-Trial world 'world', 200, 5, 600
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 400)

function Show-Results([string]$what, [int]$right, [int]$wrong, [int]$unknown) {
    Check "${what}: $right right, $wrong wrong, $unknown unknown" { $right -gt 0 -and $wrong -eq 0 -and $unknown -le ($right + $unknown) / 100 }
}

# Twelve apps at once, with 25 sites each. As on the internet, many sites have the same address. Each name says which app
# has asked for it.
$folder = (Resolve-Path $out).Path
$apps = 1..12 | ForEach-Object { Copy-Item $curl "$out/app-$_.exe" -Force; (Resolve-Path "$out/app-$_.exe").Path }
function Test-Apps([string]$what, [string]$scheme, [string[]]$addresses) {
    $port = if ($scheme -eq 'https') { 443 } else { 80 }
    $before = (Get-Log).Count
    $started = foreach ($app in $apps) {
        $name = [IO.Path]::GetFileNameWithoutExtension($app)
        $options = foreach ($number in 1..25) {
            $site = "site-$number.$name.test"
            "url = `"${scheme}://$site/`"", 'output = "NUL"', "resolve = `"${site}:${port}:$($addresses[$number % $addresses.Count])`""
        }
        Set-Content "$out/$name.cfg" $options
        # Nobody answers over HTTPS, but the names are on their way.
        Start-Process $app '--parallel', '--parallel-immediate', '--silent', '--max-time', 3, '--config', "$out/$name.cfg" -RedirectStandardOutput "$out/$name.txt" -PassThru -NoNewWindow
    }
    $started | Wait-Process -Timeout 60
    $lines = { @(Get-Log | Select-Object -Skip $before | Select-String "^tcp`t" | ForEach-Object { , ($_.Line -split "`t") } | Where-Object { $_[1] -in $apps -or $_[3] -match '\.app-\d+\.test$' }) }
    $null = Wait-Until 20 { (& $lines).Count -ge 300 } # the log waits for Windows' own events
    $apps_right = $sites_right = $wrong_apps = $wrong_sites = 0
    foreach ($line in & $lines) {
        $app, $site = $line[1], $line[3]
        $name = if ($site -match '^site-\d+\.(app-\d+)\.test$') { $Matches[1] }
        $is_app = $name -and $app -eq "$folder\$name.exe"
        if ($is_app) { $apps_right++; $sites_right++ } elseif ($app -ne '?' -and $site -ne '?') { $wrong_apps++; $wrong_sites++; Write-Host "        $app at $site" }
        elseif ($app -ne '?') { $apps_right++ } elseif ($site -ne '?') { $sites_right++ }
    }
    Show-Results "$what, apps of 300 connections" $apps_right $wrong_apps (300 - $apps_right - $wrong_apps)
    Show-Results "$what, sites of 300 connections" $sites_right $wrong_sites (300 - $sites_right - $wrong_sites)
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
$unknown = 300 - $quick.Count + @($quick | Where-Object { $_ -eq '?' }).Count
Show-Results 'apps of 300 connections' $right (300 - $right - $unknown) $unknown

Write-Host '== Calls and games'
$truth = @{}
foreach ($number in 1..6) {
    $app = "$out/call-$number.exe"
    Copy-Item $trial $app -Force
    foreach ($port in & $app call $(if ($number % 2) { '198.18.0.10' } else { '2001:db8::10' }) 20) { $truth[$port] = (Resolve-Path $app).Path }
}
Stop-Doorman $doorman # so that it tells about those that aren't over yet
$right = $wrong = 0
foreach ($line in Get-Log | Select-String "^udp`t") {
    $words = $line.Line -split "`t"
    $is = $truth[$words[-1] -replace 'from port ']
    if ($is -and $words[1] -eq $is) { $right++ } elseif ($is -and $words[1] -ne '?') { $wrong++ }
}
Show-Results "apps of $($truth.Count) calls" $right $wrong ($truth.Count - $right - $wrong)

$world.Kill()
exit $script:failed
