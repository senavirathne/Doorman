# measure.ps1 <Mbit/s> <delay in ms, each way> <rounds>: compares the test network with and without Doorman, in turns.
param([Parameter(Mandatory)][int]$speed, [Parameter(Mandatory)][double]$delay, [int]$rounds = 4, [int]$mtu = 1500)
. $PSScriptRoot/common.ps1

$measure = "$out/Measure.exe"
Copy-Item $trial $measure -Force
$world = Start-Trial world 'world', $speed, $delay, 1500
$results = @{ without = @(); with = @() }
$phases = @()

function Measure-Without { $results.without += & $measure measure 198.18.0.10 5 | ConvertFrom-Json }

function Measure-With {
    $doorman = Start-Trial doorman (@('run') + $scope + '--mtu', $mtu, '--seconds', 200)
    $before = $doorman.TotalProcessorTime
    $start = Get-Date
    $result = & $measure measure 198.18.0.10 5 | ConvertFrom-Json
    $doorman.Refresh()
    $share = ($doorman.TotalProcessorTime - $before).TotalSeconds / ((Get-Date) - $start).TotalSeconds / $env:NUMBER_OF_PROCESSORS
    $result | Add-Member processor ($share * 100)
    $result | Add-Member memory ($doorman.PeakWorkingSet64 / 1MB)
    $results.with += $result
    Start-Sleep 1
    $script:phases += Get-Log | Select-String 'connect\.example.*\tapp ([\d.]+) ms, site ([\d.]+) ms, connected ([\d.]+) ms' | ForEach-Object { , ($_.Matches[0].Groups[1..3].Value | ForEach-Object { [double]$_ }) }
    Stop-Doorman $doorman
}

foreach ($round in 1..$rounds) {
    if ($round % 2) { Measure-Without; Measure-With } else { Measure-With; Measure-Without }
}

function Get-Median($numbers) {
    $sorted = @($numbers | Sort-Object)
    ($sorted[[math]::Floor(($sorted.Count - 1) / 2)] + $sorted[[math]::Floor($sorted.Count / 2)]) / 2
}

Write-Host "`n== $speed Mbit/s, $delay ms each way, MTU $mtu, $rounds rounds: medians (lowest to highest)"
$lines = foreach ($name in 'download', 'upload', 'idle', 'idle_95', 'under_load', 'under_load_95', 'new_connections', 'new_connections_95', 'idle_lost', 'under_load_lost') {
    $values = foreach ($way in 'without', 'with') {
        $numbers = $results.$way.$name
        $median = Get-Median $numbers
        [pscustomobject]@{ Median = $median; Text = '{0:0.00} ({1:0.00} to {2:0.00})' -f $median, ($numbers | Measure-Object -Minimum).Minimum, ($numbers | Measure-Object -Maximum).Maximum }
    }
    $difference = $values[1].Median - $values[0].Median
    $isSpeed = $name -in 'download', 'upload'
    $target = switch -Regex ($name) { 'download|upload' { -5 } '^idle(_95)?$' { 3 } '^under_load(_95)?$' { 10 } 'lost' { 0.05 } }
    $change = if ($isSpeed) { $difference / $values[0].Median * 100 } else { $difference }
    $verdict = if ($null -eq $target) { '' } elseif ($isSpeed) { if ($change -gt $target) { 'within' } else { 'MISSED' } } elseif ($change -lt $target) { 'within' } else { 'MISSED' }
    $unit = if ($isSpeed) { 'Mbit/s' } elseif ($name -match 'lost') { '%' } else { 'ms' }
    [pscustomobject]@{ What = "$name ($unit)"; Without = $values[0].Text; With = $values[1].Text; Difference = ('{0:+0.00;-0.00}' -f $change) + $(if ($isSpeed) { ' %' } else { " $unit" }); Target = $verdict }
}
$lines | Format-Table -AutoSize | Out-String -Width 200 | Write-Host
Write-Host "Doorman's share of the whole processor while measuring: $('{0:0.0}' -f (Get-Median $results.with.processor)) %, memory at most $('{0:0}' -f ($results.with.memory | Measure-Object -Maximum).Maximum) MB"
Write-Host "(per processor core: $('{0:0}' -f ((Get-Median $results.with.processor) * $env:NUMBER_OF_PROCESSORS)) %)"
if ($phases) {
    $texts = 0..2 | ForEach-Object { $part = $_; '{0:0.0}' -f (Get-Median ($phases | ForEach-Object { $_[$part] })) }
    Write-Host "A new connection, medians: app found in $($texts[0]) ms; from its acceptance, site known after $($texts[1]) ms, connected to the server after $($texts[2]) ms"
}
Write-Host 'Ways to open a connection, without Doorman:'
& $trial connecting 198.18.0.10:80 | ForEach-Object { Write-Host "        $_" }

# Without traffic
$doorman = Start-Trial doorman (@('run') + $scope + '--mtu', $mtu, '--seconds', 200)
Start-Sleep 2
$doorman.Refresh()
$before = $doorman.TotalProcessorTime
Start-Sleep 30
$doorman.Refresh()
Write-Host "Idle: $('{0:0.000}' -f (($doorman.TotalProcessorTime - $before).TotalSeconds / 30 / $env:NUMBER_OF_PROCESSORS * 100)) % of the whole processor"
Stop-Doorman $doorman
$world.Kill()
