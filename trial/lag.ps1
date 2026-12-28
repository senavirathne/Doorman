# An experiment: what makes some new connections slow?
. $PSScriptRoot/common.ps1
$measure = "$out/Measure.exe"
Copy-Item $trial $measure -Force
$world = Start-Trial world 'world', 1000, 2, 1500
Write-Host '                             half     95 %     99 %      all   (milliseconds)'
foreach ($round in 1..3) {
    & $measure connect 198.18.0.10 500 | ForEach-Object { Write-Host ('{0,-15} {1}' -f 'without', $_) }
    foreach ($way in 'direct-tokio', 'thread-tokio', 'direct-thread', 'thread-thread') {
        $env:TRIAL_LOG, $env:TRIAL_ACCEPT = $way -split '-'
        $doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 200)
        & $measure connect 198.18.0.10 500 | ForEach-Object { Write-Host ('{0,-15} {1}' -f $way, $_) }
        Start-Sleep 6
        Stop-Doorman $doorman
        $times = @(Get-Log | Select-String 'connect\.example.*accepted ([\d.]+)' | ForEach-Object { [double]$_.Matches[0].Groups[1].Value } | Sort-Object)
        if ($times) { Write-Host ('{0,-15} accepted  {1,8:0.0} {2,8:0.0} {3,8:0.0} {4,8:0.0}   of {5}' -f $way, $times[$times.Count * 0.5], $times[$times.Count * 0.95], $times[$times.Count * 0.99], $times[-1], $times.Count) }
        Get-Log | Select-String '^stopped' | ForEach-Object { Write-Host "                $_" }
    }
}
