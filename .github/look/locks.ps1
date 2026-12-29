# Temporary: lets Doorman crash again and again, and looks after each crash whether Windows' filter still takes changes.
param([int]$seed, [string]$mode)
. $PSScriptRoot/../../trial/common.ps1
$look = "$PSScriptRoot/target/release/look.exe"
$world = Start-Trial world 'world', 1000, 5, 1500
$random = [Random]::new($seed)
$end = (Get-Date).AddMinutes(5)
$crashes = 0; $hits = 0
while ((Get-Date) -lt $end -and $hits -lt 3) {
    $words = @('run') + $(if ($mode -eq 'strict') { '--strict' }) + $scope
    $process = Start-Process $trial $words -PassThru -NoNewWindow -RedirectStandardOutput "$out/midway.txt" -RedirectStandardError "$out/midway-errors.txt"
    $time = $random.Next(100, 1200)
    Start-Sleep -Milliseconds $time
    $process.Kill()
    $process.WaitForExit()
    $crashes++
    $job = Start-Process $look -PassThru -NoNewWindow -RedirectStandardOutput "$out/look.txt"
    $null = $job.Handle
    if (-not $job.WaitForExit(1500)) {
        $hits++
        Write-Host "== hit after $crashes crashes, killed after $time ms (process $($process.Id)); midway:"
        Get-Content "$out/midway.txt", "$out/midway-errors.txt" | Write-Host
        Get-Process doorman-trial -ErrorAction SilentlyContinue | ForEach-Object { "  alive: $($_.Id) $($_.StartTime) threads $($_.Threads.Count) handles $($_.HandleCount)" } | Write-Host
        $cdb = Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\Debuggers\*\cdb.exe' -ErrorAction SilentlyContinue | Where-Object FullName -match $(if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }) | Select-Object -First 1
        if ($cdb -and $hits -le 2) {
            $bfe = (Get-CimInstance Win32_Service -Filter "Name = 'BFE'").ProcessId
            Write-Host "  $($cdb.FullName) on process $bfe"
            & $cdb.FullName -pvr -p $bfe -c '.symfix; .reload; ~*kc 30; qd' 2>&1 | Select-String -NotMatch '^\*|^ModLoad' | Select-Object -First 400 | Write-Host
        } else { Write-Host '  no debugger here' }
        $job.WaitForExit()
        Get-Content "$out/look.txt" | Write-Host
    }
}
Write-Host "== $crashes crashes, $hits hits"
& $trial forget
$world.Kill()
