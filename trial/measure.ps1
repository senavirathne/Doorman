# measure.ps1 <Mbit/s> <delay in ms, each way> <rounds>: compares the test network alone, with Windows' own filter, and with
# Doorman, in turns.
param([Parameter(Mandatory)][int]$speed, [Parameter(Mandatory)][double]$delay, [int]$rounds = 4, [int]$mtu = 1500)
. $PSScriptRoot/common.ps1

$measure = "$out/Measure.exe"
Copy-Item $trial $measure -Force
$world = Start-Trial world 'world', $speed, $delay, 1500
$results = @{ without = @(); filter = @(); with = @() }
$phases = @()
$losses = @()

function Measure-Without { $results.without += & $measure measure 198.18.0.10 5 | ConvertFrom-Json }

# As far as the filter can take Doorman's place: it blocks an app, and tells about each connection.
function Measure-Filter {
    $filter = Start-Trial filter 'filter', '--block-app', $curl, '--watch', '--seconds', 200
    $results.filter += & $measure measure 198.18.0.10 5 | ConvertFrom-Json
    $filter.Kill()
    $filter.WaitForExit()
}

function Measure-With {
    $doorman = Start-Trial doorman (@('run') + $scope + '--mtu', $mtu, '--seconds', 200)
    $before = $doorman.TotalProcessorTime
    $start = Get-Date
    $result = & $measure measure 198.18.0.10 5 | ConvertFrom-Json
    $doorman.Refresh()
    $used = ($doorman.TotalProcessorTime - $before).TotalSeconds
    $result | Add-Member processor ($used / ((Get-Date) - $start).TotalSeconds / $env:NUMBER_OF_PROCESSORS * 100)
    # Two downloads and an upload fill the line for five seconds each.
    $result | Add-Member for_a_gigabyte ($used / ((2 * $result.download + $result.upload) * 5 / 8000))
    $result | Add-Member memory ($doorman.PeakWorkingSet64 / 1MB)
    $results.with += $result
    Start-Sleep 1
    $script:phases += Get-Log | Select-String 'connect\.example.*\tapp ([\d.]+), accepted ([\d.]+), site ([\d.]+), connected ([\d.]+), answered ([\d.]+) ms' | ForEach-Object { , ($_.Matches[0].Groups[1..5].Value | ForEach-Object { [double]$_ }) }
    Stop-Doorman $doorman
    $script:losses += (Get-Log | Select-String '^stopped').Line
}

foreach ($round in 1..$rounds) {
    if ($round % 2) { Measure-Without; Measure-Filter; Measure-With } else { Measure-With; Measure-Filter; Measure-Without }
}

function Get-Median($numbers) {
    $sorted = @($numbers | Sort-Object)
    ($sorted[[math]::Floor(($sorted.Count - 1) / 2)] + $sorted[[math]::Floor($sorted.Count / 2)]) / 2
}

function Show-Comparison([string]$title, [string]$with) {
    Write-Host "`n== ${title}: $speed Mbit/s, $delay ms each way, MTU $mtu, $rounds rounds, medians (lowest to highest)"
    $names = 'download', 'upload', 'idle', 'idle_95', 'under_load', 'under_load_95', 'connecting', 'connecting_95', 'new_connections', 'new_connections_95', 'page', 'page_95', 'page_lost', 'idle_lost', 'under_load_lost'
    $lines = foreach ($name in $names) {
        $values = foreach ($way in 'without', $with) {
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
}

Show-Comparison "Windows' own filter alone" filter
Show-Comparison 'Doorman' with
Write-Host "Doorman's share of the whole processor while measuring: $('{0:0.0}' -f (Get-Median $results.with.processor)) %, memory at most $('{0:0}' -f ($results.with.memory | Measure-Object -Maximum).Maximum) MB"
Write-Host "(per processor core: $('{0:0}' -f ((Get-Median $results.with.processor) * $env:NUMBER_OF_PROCESSORS)) %)"
Write-Host "For a gigabyte, it needs $('{0:0.0}' -f (Get-Median $results.with.for_a_gigabyte)) s of one core"
if ($phases) {
    Write-Host 'A new connection, step by step, each from the one before: median (95 % within)'
    foreach ($step in 0..4) {
        $times = @($phases | ForEach-Object { if ($step -le 1) { $_[$step] } else { $_[$step] - $_[$step - 1] } } | Sort-Object)
        Write-Host ('        {0,-10} {1:0.0} ms ({2:0.0} ms)' -f ('app', 'accepted', 'site', 'connected', 'answered')[$step], (Get-Median $times), $times[[math]::Ceiling($times.Count * 0.95) - 1])
    }
}
$lost = foreach ($way in 'without', 'with') { [math]::Round(($results.$way.under_load_lost | Measure-Object -Sum).Sum * 4) }
Write-Host "Small packets lost while the line was full, in all rounds: $($lost[0]) of $(400 * $rounds) without Doorman, $($lost[1]) of $(400 * $rounds) with it"
$losses | Sort-Object -Unique | ForEach-Object { Write-Host "Doorman's own losses: $($_ -replace "stopped\t")" }

# Without traffic. What wakes the processor up is what costs a battery.
$world.Kill()
$world.WaitForExit()
Start-Sleep 1
$doorman = Start-Trial doorman (@('run') + $scope + '--mtu', $mtu, '--seconds', 200)
Start-Sleep 10 # at first, it looks at the network more often
$doorman.Refresh()
$before = $doorman.TotalProcessorTime
$count = { (Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $($doorman.Id)" | Measure-Object ContextSwitchesPersec -Sum).Sum }
$switches = & $count
Start-Sleep 30
$wakes = ((& $count) - $switches) / 30
$doorman.Refresh()
$share = ($doorman.TotalProcessorTime - $before).TotalSeconds / 30 / $env:NUMBER_OF_PROCESSORS * 100
Write-Host ('Idle: {0:0.000} % of the whole processor, {1:0.0} wake-ups each second' -f $share, $wakes)
Stop-Doorman $doorman
