# measure.ps1 <Mbit/s> <delay in ms, each way> <rounds>: measures the test network without Doorman and with it, in turns.
# Saves the results for the report. These computers also have to be the internet, and that is too much for them with a gigabit in
# both directions at once.
param([Parameter(Mandatory)][int]$speed, [Parameter(Mandatory)][double]$delay, [int]$rounds = 4)
$options = @(if ($speed -ge 1000) { '--one-way' })
. $PSScriptRoot/common.ps1

$measure = "$out/Measure.exe"
Copy-Item $trial $measure -Force
$world = Start-Trial world 'world', $speed, $delay, 1700
$used = @() # by Doorman, for each round

# How the servers have sent, without Doorman and with it.
function Show-Line([string]$when) {
    $lines = @(Get-Content "$out/world.txt")
    $new = $lines | Select-Object -Skip $script:seen | Where-Object { $_ -match '(\d+) timeouts, (\d+) times quickly again, (\d+) kB again of (\d+) kB' -and [int]$Matches[4] -gt 1000 } | ForEach-Object { , ([int[]]$Matches[1..4]) }
    $script:seen = $lines.Count
    $sum = 0..3 | ForEach-Object { $column = $_; ($new | ForEach-Object { $_[$column] } | Measure-Object -Sum).Sum }
    Write-Host "Servers ${when}: $(@($new).Count) downloads, $($sum[0]) timeouts, $($sum[1]) times quickly again, $($sum[2]) kB again of $($sum[3]) kB"
}
$script:seen = 0

function Measure-Without {
    & $measure measure 198.18.0.10 5 @options | ConvertFrom-Json
    if ($LASTEXITCODE) {
        if ($doorman) { Get-Log | Select-Object -Last 12 | Write-Host }
        throw "The measurement has failed $(if ($doorman) { 'with' } else { 'without' }) Doorman"
    }
}

function Measure-With {
    $doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 200)
    $before, $start = $doorman.TotalProcessorTime, (Get-Date)
    $result = Measure-Without
    $time = ((Get-Date) - $start).TotalSeconds
    $doorman.Refresh()
    $seconds = ($doorman.TotalProcessorTime - $before).TotalSeconds
    # Each time, the line is full for six seconds.
    $gigabytes = ('download', 'upload', 'both', 'call' | ForEach-Object { $result.$_.download + $result.$_.upload } | Measure-Object -Sum).Sum * 6 / 8000
    $script:used += [pscustomobject]@{ processor = $seconds / $time / $env:NUMBER_OF_PROCESSORS * 100; for_a_gigabyte = $seconds / $gigabytes; memory = $doorman.PeakWorkingSet64 / 1MB }
    # How each transfer has done on both of its sides.
    Start-Sleep 6
    Get-Log | Select-String "(up|down)load\.example\t.*\t(to the app[^\t]*)" | ForEach-Object { Write-Host "  $($_.Matches[0].Groups[1].Value)load $($_.Matches[0].Groups[2].Value)" }
    Stop-Doorman $doorman
    Write-Host "Doorman's own losses: $((Get-Log | Select-String '^stopped').Line -replace "stopped`t")"
    $result
}

$measured = foreach ($round in 1..$rounds) {
    if ($round % 2) {
        $without = Measure-Without; Show-Line 'without'; $with = Measure-With; Show-Line 'with'
    } else {
        $with = Measure-With; Show-Line 'with'; $without = Measure-Without; Show-Line 'without'
    }
    @{ without = $without; with = $with }
}
foreach ($way in 'without', 'with') {
    $all = foreach ($round in $measured) { foreach ($load in 'download', 'upload', 'both', 'call') { $round.$way.$load.standstill } }
    Write-Host "Standstills $way Doorman, in ms: $(($all | Sort-Object -Descending | ForEach-Object { [int]$_ }) -join ', ')"
}
$world.Kill()
$world.WaitForExit()
Start-Sleep 1

# Without traffic. What wakes the processor up is what costs a battery.
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 200)
Start-Sleep 10 # at first, it looks at the network more often
$doorman.Refresh()
$before = $doorman.TotalProcessorTime
$count = { (Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $($doorman.Id)" | Measure-Object ContextSwitchesPersec -Sum).Sum }
$switches = & $count
Start-Sleep 30
$wakes = ((& $count) - $switches) / 30
$doorman.Refresh()
$idle = ($doorman.TotalProcessorTime - $before).TotalSeconds / 30 / $env:NUMBER_OF_PROCESSORS * 100
Stop-Doorman $doorman

$windows = Get-CimInstance Win32_OperatingSystem
$processor = @(Get-CimInstance Win32_Processor)[0].Name.Trim()
New-Item "$PSScriptRoot/results" -ItemType Directory -Force | Out-Null
$file = "$PSScriptRoot/results/$env:PROCESSOR_ARCHITECTURE-$speed-$delay.json"
@{
    machine = "$($windows.Caption -replace '^Microsoft ') ($($windows.Version)), $processor, $env:NUMBER_OF_PROCESSORS cores"
    line = "$speed Mbit/s, $delay ms each way"
    rounds = @($measured)
    idle_processor = $idle
    wakes = $wakes
    processor = ($used.processor | Measure-Object -Average).Average
    for_a_gigabyte = ($used.for_a_gigabyte | Measure-Object -Average).Average
    memory = ($used.memory | Measure-Object -Maximum).Maximum
} | ConvertTo-Json -Depth 8 | Set-Content $file
& $trial report 'this computer alone' $file
exit 0 # the report on all results decides
