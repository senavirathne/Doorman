# queue.ps1 <rounds>: where small packets are held up during a download, without Doorman and with several variants of it, in turns.
param([int]$rounds = 6)
. $PSScriptRoot/../trial/common.ps1
$apps = "$out/Measure.exe"
Copy-Item $trial $apps -Force
$firewall = (Resolve-Path "$PSScriptRoot/../target/release/doorman.exe").Path
$rules = "$out/doorman.rules"
Set-Content $rules 'allow * *'
New-Item C:\look -ItemType Directory -Force | Out-Null
New-Service Doorman -BinaryPathName "`"$firewall`" --rules `"$rules`" run" -StartupType Manual | Out-Null
$world = Start-Trial world 'world', 1000, 2, 1700
$variants = 'without', 'as it is', 'own', 'own first', 'events'
foreach ($round in 1..$rounds) {
    foreach ($number in 0..4) {
        $variant = $variants[($number + $round) % 5]
        if ($variant -ne 'without') {
            Set-Content C:\look\variant.txt $variant
            & $firewall start
            Start-Sleep 1
        }
        "== ${variant}: $((& $apps queue 198.18.0.10 8) -join "`n")"
        if ($variant -ne 'without') { & $firewall quit }
        Start-Sleep 1
    }
}
$world.Kill()
$world.WaitForExit()
Remove-Service Doorman
