# Temporary: which of the first connections fail, for the test network and for Doorman?
. $PSScriptRoot/common.ps1
function Test-Many([string]$what, [int]$count) {
    $failed = foreach ($number in 1..$count) {
        $answer = & $curl --silent --show-error --max-time 3 --resolve 'open.test:80:198.18.0.10' 'http://open.test/' 2>&1
        if ("$answer" -notmatch 'This is open') { "${number}: $answer" }
    }
    Write-Host "== ${what}: $(@($failed).Count) of $count fail: $($failed -join '; ')"
}
function Get-Setting { (netsh.exe advfirewall show global | Select-String 'StatefulFTP') -replace '\s+', ' ' }
foreach ($setting in 'as it is', 'disable') {
    if ($setting -eq 'disable') { netsh.exe advfirewall set global statefulftp disable | Out-Null }
    Write-Host "== $(Get-Setting)"
    $world = Start-Trial world 'world', 1000, 2, 600
    Test-Many 'the test network alone' 60
    $doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 300)
    Test-Many 'Doorman, after a new start' 60
    Stop-Doorman $doorman
    Get-Log | Select-String "`tended" | ForEach-Object { Write-Host "    $_" }
    $world.Kill(); $world.WaitForExit(); Start-Sleep 1
}
