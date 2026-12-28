# test.ps1: tries the relay in the test network. It needs an administrator.
$ErrorActionPreference = 'Stop'
$trial = "$PSScriptRoot/target/release/doorman-trial.exe"
$out = Join-Path ([IO.Path]::GetTempPath()) 'trial'
New-Item $out -ItemType Directory -Force | Out-Null
$curl = "$env:SystemRoot\System32\curl.exe"
$script:failed = 0

function Check([string]$what, [scriptblock]$test) {
    $isRight = try { [bool](& $test) } catch { Write-Host "        $_"; $false }
    Write-Host "$(if ($isRight) { 'ok    ' } else { 'FAILED' })  $what"
    if (-not $isRight) { $script:failed++ }
}

function Wait-Until([double]$seconds, [scriptblock]$test) {
    $end = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -gt $end) { return $false }
        Start-Sleep -Milliseconds 20
    }
    $true
}

# Starts the trial in the background, and waits until it is ready.
function Start-Trial([string]$name, [string[]]$words) {
    $words = $words | ForEach-Object { if ($_ -match ' ') { "`"$_`"" } else { $_ } }
    $process = Start-Process $trial $words -RedirectStandardOutput "$out/$name.txt" -RedirectStandardError "$out/$name-errors.txt" -PassThru -NoNewWindow
    $null = $process.Handle # so that its exit code stays known
    if (-not (Wait-Until 30 { $process.HasExited -or (Select-String -Quiet '^ready' "$out/$name.txt") }) -or $process.HasExited) {
        Get-Content "$out/$name.txt", "$out/$name-errors.txt" | Write-Host
        throw "$name isn't ready"
    }
    Write-Host "        $name is $(Get-Content "$out/$name.txt" -TotalCount 1)"
    $process
}

# Asks a server of the test network for its page. The name decides which site that is.
function Get-Site([string]$name, [string]$address = '198.18.0.10', [string]$program = $curl) {
    & $program --silent --show-error --max-time 5 --resolve "${name}:80:$address" "http://$name/" 2>&1
}

function Get-Log { Get-Content "$out/doorman.txt" }

Write-Host '== The test network, without Doorman'
$world = Start-Trial world 'world', 1000, 5, 900
Check 'a server answers over IPv4' { (Get-Site direct.test) -eq 'This is direct.test.' }
Check 'a server answers over IPv6' { (Get-Site direct.test '[2001:db8::10]') -eq 'This is direct.test.' }

Write-Host '== With Doorman'
$otherCurl = "$out/Blocked app.exe"
Copy-Item $curl $otherCurl
$scope = '198.18.0.0/16', '198.19.0.0/16', '2001:db8::/33', '2001:db8:8000::/33' | ForEach-Object { '--only', $_ }
$rules = '--block-site', 'blocked.test', '--block-app', $otherCurl, '--limit', 'slow.test=4'
$doorman = Start-Trial doorman (@('run') + $scope + $rules + '--seconds', 800)
Get-NetAdapter | Where-Object InterfaceDescription -match 'Doorman|Wintun' | Format-Table Name, InterfaceDescription, Status -AutoSize | Out-String | Write-Host

Check 'a server answers over IPv4' { (Get-Site open.test) -eq 'This is open.test.' }
Check 'a server answers over IPv6' { (Get-Site open.test '[2001:db8::10]') -eq 'This is open.test.' }
Check 'Doorman knows the app and the site' { @(Get-Log | Select-String 'curl\.exe\t.*curl\.exe\topen\.test\t.*allowed').Count -eq 2 }
Check 'a blocked site is out of reach over IPv4' { (Get-Site blocked.test) -match 'reset|Recv failure' }
Check 'a blocked site is out of reach over IPv6' { (Get-Site www.blocked.test '[2001:db8::10]') -match 'reset|Recv failure' }
Check 'another site at the same address is not' { (Get-Site notblocked.test) -eq 'This is notblocked.test.' }
Check 'a blocked app is out of reach of all sites' { (Get-Site open.test -program $otherCurl) -match 'connect' }
Check 'over IPv6 too' { (Get-Site open.test '[2001:db8::10]' $otherCurl) -match 'connect' }
foreach ($address in '198.18.0.10', '[2001:db8::10]') {
    $speed = & $curl --silent --output NUL --write-out '%{speed_download}' --resolve "slow.test:80:$address" http://slow.test/download/2500000
    $speed = [double]$speed * 8 / 1e6
    Check "a limit of 4 Mbit/s leads to $($speed.ToString('0.0')) Mbit/s at $address" { $speed -gt 3.6 -and $speed -lt 4.4 }
}

Write-Host '== The end'
Get-Log | Write-Host
& $trial stop
Check 'Doorman ends when it should' { $doorman.WaitForExit(5000) -and $doorman.ExitCode -eq 0 }
Check 'its adapter is gone' { -not (Get-NetAdapter -IncludeHidden -Name Doorman -ErrorAction SilentlyContinue) }
Check 'the network works as before' { (Get-Site direct.test) -eq 'This is direct.test.' }

Write-Host '== A crash'
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 300)
Check 'a server answers' { (Get-Site open.test) -eq 'This is open.test.' }
$start = Get-Date
$doorman.Kill()
Check 'the network works again within five seconds' { Wait-Until 5 { (Get-Site direct.test) -eq 'This is direct.test.' } }
Write-Host "        after $([int]((Get-Date) - $start).TotalMilliseconds) ms"
Check 'its adapter is gone' { -not (Get-NetAdapter -IncludeHidden -Name Doorman -ErrorAction SilentlyContinue) }

$world.Kill()
Write-Host "`n$script:failed failed"
exit $script:failed
