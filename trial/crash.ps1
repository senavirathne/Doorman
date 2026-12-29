# crash.ps1: what happens when something goes wrong. Everything here is about the test network.
. $PSScriptRoot/common.ps1
$log = "$out/service.txt"

function Test-Site([string]$name = 'open.test') { (& $curl --silent --max-time 1 --connect-timeout 1 --resolve "${name}:80:198.18.0.10" "http://$name/" 2>$null) -eq "This is $name." }

# How long something takes to become true. Looks again and again.
function Get-Milliseconds([double]$most, [scriptblock]$test) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    if (Wait-Until $most $test) { [int]$watch.ElapsedMilliseconds } else { [double]::PositiveInfinity }
}

function Install-Service([string]$restart, [string[]]$options) {
    Remove-Item $log -ErrorAction SilentlyContinue
    $command = "`"$trial`" service --log `"$log`" --block-site blocked.test $($scope -join ' ') $($options -join ' ')"
    New-Service DoormanTrial -BinaryPathName $command -StartupType Manual | Out-Null
    sc.exe failure DoormanTrial reset= 0 actions= $restart | Out-Null
    Start-Service DoormanTrial
}

function Get-ServiceProcess { Get-Process -Id (Get-CimInstance Win32_Service -Filter "Name = 'DoormanTrial'").ProcessId }

function Uninstall-Service {
    Stop-Service DoormanTrial
    Remove-Service DoormanTrial
}

$world = Start-Trial world 'world', 1000, 5, 1500

Write-Host '== Normal mode: the service crashes, and Windows starts it again after a second'
Install-Service 'restart/1000/restart/1000/restart/1000'
Check 'the service blocks a site' { (Test-Site) -and -not (Test-Site blocked.test) }
$without = foreach ($round in 1..3) {
    (Get-ServiceProcess).Kill()
    $back = Get-Milliseconds 5 { Test-Site blocked.test } # without Doorman, nothing is blocked
    $guarded = Get-Milliseconds 10 { -not (Test-Site blocked.test) -and (Test-Site) }
    Write-Host "        the network is back after $back ms, and Doorman after another $guarded ms"
    $back
    Start-Sleep 1
}
Check 'the network works within five seconds after each crash' { ($without | Measure-Object -Maximum).Maximum -lt 5000 }
Check 'the service blocks the site again' { -not (Test-Site blocked.test) }
Uninstall-Service
Check 'without the service, the network works as before' { Test-Site blocked.test }

Write-Host '== Strict mode: nothing leaves without Doorman'
Install-Service 'restart/6000/restart/6000/restart/6000' '--strict'
Check 'the service blocks a site' { (Test-Site) -and -not (Test-Site blocked.test) }
(Get-ServiceProcess).Kill()
Start-Sleep 1
$open = @(1..4 | Where-Object { (Test-Site) -or (Test-Site blocked.test) })
Check 'after a crash, nothing gets out' { -not $open }
Check 'other networks are not affected' { (& $curl --silent --max-time 10 https://example.com/) -match 'Example Domain' }
$guarded = Get-Milliseconds 20 { Test-Site }
Check "sites work again when Doorman is back, here after another $guarded ms" { $guarded -lt 15000 }
Check 'the site is still blocked' { -not (Test-Site blocked.test) }
Uninstall-Service
Check 'someone who stops Doorman has the whole network again' { Test-Site blocked.test }

# Starts Doorman, and lets it crash after a random time.
$random = [Random]::new(5)
function Invoke-Crash([string[]]$words) {
    $process = Start-Process $trial ($words + $scope) -PassThru -NoNewWindow -RedirectStandardOutput "$out/midway.txt" -RedirectStandardError "$out/midway-errors.txt"
    Start-Sleep -Milliseconds $random.Next(20, 1200)
    $process.Kill()
    $process.WaitForExit()
}

Write-Host '== Strict mode: Doorman never comes back'
$doorman = Start-Trial doorman (@('run', '--strict') + $scope)
$doorman.Kill()
Start-Sleep 1
Check 'nothing gets out' { -not (Test-Site) }
$open = foreach ($round in 1..30) { Invoke-Crash 'run', '--strict'; if (Test-Site) { $round } }
Check "nothing gets out after thirty more crashes, whenever they come $($open -join ', ')" { -not $open }
Check "Windows' filter still takes changes" { & $trial forget; $LASTEXITCODE -eq 0 }
Check 'this one command brings the network back' { Test-Site }

Write-Host '== An installation that ends midway'
Check 'the driver can be removed' { $world.Kill(); $world.WaitForExit(); Start-Sleep 1; & $trial remove-driver; $LASTEXITCODE -eq 0 }
foreach ($round in 1..12) {
    Invoke-Crash 'run'
    if ($round % 4 -eq 0) { Start-Sleep -Milliseconds 500; & $trial remove-driver 2>&1 | Out-Null }
}
Start-Sleep 2
Check 'no adapter is left' { -not (Get-NetAdapter -IncludeHidden -ErrorAction SilentlyContinue | Where-Object InterfaceDescription -match 'Doorman') }
$world = Start-Trial world 'world', 1000, 5, 1500
$doorman = Start-Trial doorman (@('run', '--block-site', 'blocked.test') + $scope)
Check 'after twelve of them, Doorman works' { (Test-Site) -and -not (Test-Site blocked.test) }

Write-Host '== A network that goes and comes back'
$world.Kill()
Check 'without a network, nothing answers' { -not (Test-Site) }
$world = Start-Trial world 'world', 1000, 5, 1500
$back = Get-Milliseconds 10 { Test-Site }
Check "it works again, $back ms after the network is back" { $back -lt 5000 }
Check 'the site is still blocked' { -not (Test-Site blocked.test) }

Write-Host '== Three hundred programs that send something and quit at once'
& $trial quick 198.18.0.10 300
Start-Sleep 8
$quick = @(Get-Log | Select-String 'quick\.test' | ForEach-Object { , ($_.Line -split "`t") })
Write-Host "        $($quick.Count) connections with a name, app known at once: $(@($quick | Where-Object { $_[1] -match 'doorman-trial\.exe' }).Count), app in the filter's events: $(@($quick | Where-Object { $_[2] -match 'doorman-trial\.exe' }).Count)"
Check 'Doorman knows the app of each' { $quick.Count -ge 295 -and @($quick | Where-Object { $_[1] -match 'doorman-trial\.exe' }).Count -eq $quick.Count }
Stop-Doorman $doorman

Write-Host '== Complete removal'
$world.Kill()
$world.WaitForExit()
Start-Sleep 1
& $trial remove-driver
Check 'the driver is gone' { -not (pnputil.exe /enum-drivers | Select-String 'wintun') }
if ($script:failed) { Get-Content $log | Select-Object -Last 20 | Write-Host }
exit $script:failed
