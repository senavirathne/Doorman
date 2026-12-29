# Temporary: which of the first large downloads and uploads fail, for the test network and for Doorman?
. $PSScriptRoot/common.ps1
[IO.File]::WriteAllBytes("$out/upload.bin", [byte[]]::new(1000000))
function Test-Many([string]$what, [int]$count) {
    foreach ($way in 'download', 'upload') {
        $failed = foreach ($number in 1..$count) {
            $words = @(if ($way -eq 'download') { 'http://open.test/download/1000000' } else { '--data-binary', "@$out/upload.bin", 'http://open.test/upload' })
            $answer = & $curl --silent --show-error --max-time 2 --output NUL --write-out '%{http_code} %{size_download} %{size_upload}' --resolve 'open.test:80:198.18.0.10' @words 2>&1
            if ("$answer" -notmatch '^200 .*1000000') { "${number}: $answer" }
        }
        Write-Host "== ${what}, ${way}s: $(@($failed).Count) of $count fail: $($failed -join '; ')"
    }
}
Write-Host "== $((Get-CimInstance Win32_OperatingSystem).Caption)"
netsh.exe advfirewall show global | Select-Object -First 30 | Write-Host
Get-MpComputerStatus -ErrorAction SilentlyContinue | Format-List AMRunningMode, NISEnabled, RealTimeProtectionEnabled | Out-String | Write-Host
Get-Service WdNisSvc, WinDefend, ALG -ErrorAction SilentlyContinue | Format-Table Name, Status | Out-String | Write-Host
$world = Start-Trial world 'world', 1000, 2, 900
Test-Many 'the test network alone' 40
$world.Kill(); $world.WaitForExit(); Start-Sleep 1
$world = Start-Trial world 'world', 1000, 2, 900
foreach ($number in 1..200) { $null = Get-Site warm.test }
$doorman = Start-Trial doorman (@('run') + $scope + '--seconds', 600)
Test-Many 'Doorman, after a new start' 40
Stop-Doorman $doorman
Get-Log | Select-String "`tended" | Select-Object -First 5 | ForEach-Object { Write-Host "    $_" }
$world.Kill()
