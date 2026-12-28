# Runs as a service of Windows would: asks the computer around this virtual machine for tasks, and tells it the results.
$server = 'http://192.168.100.1:8000'
$ProgressPreference = 'SilentlyContinue'
while ($true) {
    try {
        $task = Invoke-RestMethod "$server/next" -TimeoutSec 40
        if (-not $task.id) { continue }
        Set-Content C:\trial\task.ps1 $task.script -Encoding UTF8
        $shell = "$env:ProgramFiles\PowerShell\7\pwsh.exe"
        if (-not (Test-Path $shell)) { $shell = 'powershell.exe' }
        $output = & $shell -NoProfile -ExecutionPolicy Bypass -File C:\trial\task.ps1 2>&1 | Out-String -Width 220
        $result = @{ id = $task.id; code = $LASTEXITCODE; output = $output } | ConvertTo-Json
        $body = [Text.Encoding]::UTF8.GetBytes($result)
        foreach ($try in 1..30) {
            try { Invoke-RestMethod "$server/result" -Method Post -Body $body -TimeoutSec 10; break } catch { Start-Sleep 1 }
        }
    } catch { Start-Sleep 1 }
}
