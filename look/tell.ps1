# tell.ps1: puts a text next to the commit on GitHub, so that it is there even if this machine never answers again.
function Send-Check([string]$name, [string]$title, [string]$text, [string]$id) {
    $job = Get-Content C:\look\job.json -Raw | ConvertFrom-Json
    $output = @{ title = $title; summary = "at $((Get-Date).ToUniversalTime().ToString('HH:mm:ss'))"; text = "``````text`n$($text.Substring(0, [Math]::Min(60000, $text.Length)))`n``````" }
    $body = @{ name = $name; head_sha = $job.sha; status = 'completed'; conclusion = 'neutral'; output = $output } | ConvertTo-Json -Depth 5
    $method, $address = if ($id) { 'Patch', "/$id" } else { 'Post', '' }
    $headers = @{ Authorization = "Bearer $($job.token)"; Accept = 'application/vnd.github+json' }
    try {
        (Invoke-RestMethod -Method $method "https://api.github.com/repos/$($job.repository)/check-runs$address" -Headers $headers -Body $body -ContentType 'application/json; charset=utf-8' -TimeoutSec 20).id
    } catch { Write-Host "can't tell GitHub: $_" }
}
