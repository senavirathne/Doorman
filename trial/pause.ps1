# pause.ps1: apps that stop reading, such as a video that somebody has paused, and servers that stop reading must not slow down
# the others.
. $PSScriptRoot/common.ps1
$world = Start-Trial world 'world', 1000, 5, 1200

function Measure-Others([string]$what, [string[]]$words) {
    $others = Start-Process $trial $words -PassThru -NoNewWindow -RedirectStandardOutput "$out/others.txt" -RedirectStandardError "$out/others-errors.txt"
    $isReady = Wait-Until 40 { $others.HasExited -or (Select-String -Quiet 'paused|stalled' "$out/others.txt") }
    Start-Sleep 2 # at first, their data still fills the line
    $answers = & $trial answers 198.18.0.11 3 | ConvertFrom-Json
    $page = [bool]((& $curl --silent --max-time 3 --resolve open.test:80:198.18.0.12 http://open.test/) -match 'This is open')
    # At its start, a download can lose so many packets on the line that it stands still for a second, also without the others.
    $speeds = 1..2 | ForEach-Object {
        [double](& $curl --silent --max-time 4 --output NUL --write-out '%{speed_download}' --resolve open.test:80:198.18.0.12 http://open.test/download/50000000) * 8 / 1e6
    }
    $speed = ($speeds | Measure-Object -Maximum).Maximum
    if ($isReady -and -not $others.HasExited) { $others.Kill() }
    $others.WaitForExit()
    Check ("{0}: {1} of {2} small packets lost, slowest 5 % {3:0.0} ms, download {4:0} Mbit/s" -f $what, $answers.lost, $answers.sent, $answers.slow, $speed) { $page -and $answers.lost -le 2 -and $answers.slow -lt 25 -and $speed -gt 200 }
}

$paused = @(4, 100), @(50, 1)
# Data that an app doesn't read stays in the adapter on Windows Server, until that is full. Windows 11 doesn't do that.
if ((Get-CimInstance Win32_OperatingSystem).ProductType -eq 1) { $paused += , @(300, 0) } else { Write-Host '300 apps are only for Windows 11' }

foreach ($when in 'without', 'with') {
    Write-Host "== $when Doorman"
    if ($when -eq 'with') { $doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 500) }
    foreach ($pair in $paused) {
        Measure-Others "$($pair[0]) apps have stopped reading after $($pair[1]) MB" 'pause', '198.18.0.10', $pair[0], $pair[1], 30
    }
    foreach ($count in 1, 4, 20, 100) { Measure-Others "$count servers have stopped reading" 'stall', '198.18.0.10', $count, 30 }
}
Stop-Doorman $doorman
Write-Host "        $((Get-Log | Select-String '^stopped').Line)"
$world.Kill()
exit $script:failed
