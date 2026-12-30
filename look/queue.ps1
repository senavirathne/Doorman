# queue.ps1 <rounds>: how much work the size of the packets between apps and Doorman makes, with downloads and uploads.
param([int]$rounds = 5)
. $PSScriptRoot/../trial/common.ps1
$apps = "$out/Measure.exe"
Copy-Item $trial $apps -Force
$firewall = (Resolve-Path "$PSScriptRoot/../target/release/doorman.exe").Path
$rules = "$out/doorman.rules"
Set-Content $rules 'allow * *'
New-Item C:\look -ItemType Directory -Force | Out-Null
New-Service Doorman -BinaryPathName "`"$firewall`" --rules `"$rules`" run" -StartupType Manual | Out-Null
$world = Start-Trial world 'world', 1000, 2, 1700
$variants = 'without', 'mtu 1500', 'mtu 4000', 'mtu 9000', 'mtu 16000', 'mtu 65535'
foreach ($round in 1..$rounds) {
    foreach ($number in 0..5) {
        $variant = $variants[($number + $round) % 6]
        if ($variant -ne 'without') {
            Set-Content C:\look\variant.txt $variant
            & $firewall start
            $doorman = Get-Process -Id (Get-CimInstance Win32_Service -Filter "Name = 'Doorman'").ProcessId
            Start-Sleep 1
        }
        foreach ($way in 'down', 'up') {
            $before = if ($variant -ne 'without') { $doorman.Refresh(); $doorman.TotalProcessorTime }
            $result = (& $apps queue 198.18.0.10 6 $way) -join "`n"
            $own = if ($variant -ne 'without') { $doorman.Refresh(); ($doorman.TotalProcessorTime - $before).TotalSeconds } else { 0 }
            "== ${variant}, ${way}: $result"
            "   Doorman itself: {0:0.0} s" -f $own
        }
        if ($variant -ne 'without') { & $firewall quit }
        Start-Sleep 1
    }
}
$world.Kill()
$world.WaitForExit()
Remove-Service Doorman
