# after-restart.ps1: runs when Windows starts. GitHub's own program doesn't come back then, so this tells why Windows has restarted.
$job = Get-Content C:\look\job.json -Raw | ConvertFrom-Json
$text = & {
    "now: $((Get-Date).ToUniversalTime().ToString('HH:mm:ss'))"
    "heartbeat: $(Get-Content $job.heartbeat), at $((Get-Item $job.heartbeat).LastWriteTimeUtc.ToString('HH:mm:ss'))"
    Get-WinEvent -FilterHashtable @{ LogName = 'System'; Id = 41, 1001, 1074, 6008 } -MaxEvents 8 | Sort-Object TimeCreated | ForEach-Object {
        "$($_.TimeCreated.ToUniversalTime().ToString('HH:mm:ss')) $($_.ProviderName) $($_.Id): $($_.Message)"
        if ($_.Id -eq 41) { ([xml]$_.ToXml()).Event.EventData.Data | ForEach-Object { "    $($_.Name) = $($_.'#text')" } }
    }
    Get-ChildItem C:\Windows\Minidump, C:\Windows\MEMORY.DMP, C:\Windows\LiveKernelReports -Recurse -File -ErrorAction SilentlyContinue |
        ForEach-Object { "$($_.FullName) $($_.Length)" }
    Get-Content C:\look\watchdog.txt -ErrorAction SilentlyContinue
} 2>&1 | Out-String
. C:\look\tell.ps1
foreach ($try in 1..30) { if (Send-Check "restarted: $($job.name)" 'Windows has restarted' $text) { break }; Start-Sleep 5 }
