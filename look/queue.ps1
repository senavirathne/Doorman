# queue.ps1 <rounds> <seconds>: how a download fills the queue of the line, without Doorman and with it, in turns.
param([int]$rounds = 5, [int]$seconds = 20)
. $PSScriptRoot/../trial/common.ps1
$apps = "$out/Measure.exe"
Copy-Item $trial $apps -Force
$firewall = (Resolve-Path "$PSScriptRoot/../target/release/doorman.exe").Path
$rules = "$out/doorman.rules"
Set-Content $rules 'allow * *'
New-Service Doorman -BinaryPathName "`"$firewall`" --rules `"$rules`" run" -StartupType Manual | Out-Null
$world = Start-Trial world 'world', 1000, 2, 1700
foreach ($round in 1..$rounds) {
    "round ${round}: without Doorman: $(& $apps queue 198.18.0.10 $seconds)"
    & $firewall start
    Start-Sleep 2
    "round ${round}: with Doorman:    $(& $apps queue 198.18.0.10 $seconds)"
    & $firewall quit
    Start-Sleep 1
}
$world.Kill()
$world.WaitForExit()
Remove-Service Doorman
'---- the line'
Get-Content "$out/world.txt"
