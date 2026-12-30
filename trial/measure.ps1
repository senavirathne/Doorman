# measure.ps1 <Mbit/s> <delay in ms, each way> [-firewall <doorman.exe>]: measures the test network without Doorman and with it, in
# turns. With the path of the real firewall, that is the service that people have, with some rules. Otherwise it is the trial.
# Saves the results for the report. That needs at least seven rounds to tell what is chance.
# Both directions at once are only for some lines. These computers also have to be the internet, and a gigabit in both
# directions is too much for them. And how the two directions share a long line is chance: from 40 to 80 of 100 Mbit/s, also
# without Doorman.
param([Parameter(Mandatory)][int]$speed, [Parameter(Mandatory)][double]$delay, [int]$rounds = 8, [string]$firewall)
$options = @(if ($speed -ge 1000 -or $delay -ge 50) { '--one-way' })
. $PSScriptRoot/common.ps1

$measure = "$out/Measure.exe"
Copy-Item $trial $measure -Force
$world = Start-Trial world 'world', $speed, $delay, 1700
$used = @() # by Doorman, for each round

if ($firewall) {
    $firewall = (Resolve-Path $firewall).Path
    $rules = "$out/doorman.rules"
    Set-Content $rules 'allow * *', 'block C:\Windows\System32\ftp.exe *', 'block * ads*.example.com', 'slow * slow.test to 4 Mbit/s'
    New-Service Doorman -BinaryPathName "`"$firewall`" --rules `"$rules`" run" -StartupType Manual | Out-Null
}

function Start-Doorman {
    if (-not $firewall) { return Start-Trial doorman (@('run') + $scope + '--seconds', 200) }
    & $firewall start
    if ($LASTEXITCODE) { throw "Doorman doesn't start" }
    Get-Process -Id (Get-CimInstance Win32_Service -Filter "Name = 'Doorman'").ProcessId
}

# Says what Doorman itself has lost, as far as it says that.
function Stop-Measured($doorman) {
    if (-not $firewall) {
        Stop-Doorman $doorman
        Write-Host "Doorman's own losses: $((Get-Log | Select-String '^stopped').Line -replace "stopped`t")"
    } else {
        & $firewall quit
        if ($LASTEXITCODE) { throw "Doorman doesn't stop" }
    }
}

function Measure-Without {
    & $measure measure 198.18.0.10 5 @options | ConvertFrom-Json
    if ($LASTEXITCODE) {
        if ($doorman -and -not $firewall) { Get-Log | Select-Object -Last 12 | Write-Host }
        Get-NetTCPConnection | Where-Object { "$($_.LocalAddress) $($_.RemoteAddress)" -match '198\.1[89]\.|10\.255\.77\.' } |
            Format-Table LocalAddress, LocalPort, RemoteAddress, RemotePort, State, OwningProcess | Out-String -Width 150 | Write-Host
        throw "The measurement has failed $(if ($doorman) { 'with' } else { 'without' }) Doorman"
    }
}

function Measure-With {
    $doorman = Start-Doorman
    $before, $start = $doorman.TotalProcessorTime, (Get-Date)
    $result = Measure-Without
    $time = ((Get-Date) - $start).TotalSeconds
    $doorman.Refresh()
    $seconds = ($doorman.TotalProcessorTime - $before).TotalSeconds
    # The line is full for six seconds, or for eleven with both directions.
    $megabits = 6 * ($result.download.download + $result.upload.upload) + 11 * ($result.both.download + $result.both.upload + $result.call.download + $result.call.upload)
    $gigabytes = $megabits / 8000
    $script:used += [pscustomobject]@{ processor = $seconds / $time / $env:NUMBER_OF_PROCESSORS * 100; for_a_gigabyte = $seconds / $gigabytes; memory = $doorman.PeakWorkingSet64 / 1MB }
    Stop-Measured $doorman
    $result
}

$measured = foreach ($round in 1..$rounds) {
    if ($round % 2) { $without = Measure-Without; $with = Measure-With } else { $with = Measure-With; $without = Measure-Without }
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
$doorman = Start-Doorman
Start-Sleep 10 # at first, it looks at the network more often
$doorman.Refresh()
$before = $doorman.TotalProcessorTime
$count = { (Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $($doorman.Id)" | Measure-Object ContextSwitchesPersec -Sum).Sum }
$switches = & $count
Start-Sleep 30
$wakes = ((& $count) - $switches) / 30
$doorman.Refresh()
$idle = ($doorman.TotalProcessorTime - $before).TotalSeconds / 30 / $env:NUMBER_OF_PROCESSORS * 100
Stop-Measured $doorman
if ($firewall) { Remove-Service Doorman }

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
