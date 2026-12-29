# pause.ps1: apps that stop reading, such as a video that somebody has paused, must not slow down the others.
. $PSScriptRoot/common.ps1
$world = Start-Trial world 'world', 1000, 5, 900

function Show-Others([string]$when, [int]$count, [int]$megabytes) {
    $paused = Start-Process $trial 'pause', '198.18.0.10', $count, $megabytes, 8 -PassThru -NoNewWindow -RedirectStandardOutput "$out/paused.txt" -RedirectStandardError "$out/paused-errors.txt"
    $null = Wait-Until 40 { $paused.HasExited -or (Select-String -Quiet 'paused' "$out/paused.txt") }
    Start-Sleep 1
    $answers = & $trial answers 198.18.0.11 4 | ConvertFrom-Json
    $page = [bool]((& $curl --silent --max-time 3 --resolve open.test:80:198.18.0.12 http://open.test/) -match 'This is open')
    $speed = & $curl --silent --max-time 6 --output NUL --write-out '%{speed_download}' --resolve open.test:80:198.18.0.12 http://open.test/download/50000000
    Write-Host ("        {0}: {1} paused after {2} MB: {3} of {4} small packets lost, slowest 5 % {5:0.0} ms, a page answers: {6}, download {7:0} Mbit/s" -f $when, $count, $megabytes, $answers.lost, $answers.sent, $answers.slow, $page, ([double]$speed * 8 / 1e6))
    $null = $paused.WaitForExit(20000)
}

foreach ($doorman in $false, $true) {
    $when = if ($doorman) { 'with Doorman' } else { 'without' }
    if ($doorman) { $process = Start-Trial doorman (@('run') + $scope + '--seconds', 400) }
    foreach ($pair in @(@(1, 1), @(1, 100), @(4, 100), @(50, 1), @(150, 1), @(300, 0))) { Show-Others $when $pair[0] $pair[1] }
    if ($doorman) { Stop-Doorman $process; Write-Host "        $((Get-Log | Select-String '^stopped').Line)" }
}
$world.Kill()
exit 0
