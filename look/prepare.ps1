# prepare.ps1 <name>: has the machine tell GitHub if Windows restarts, such as after a crash.
param([string]$name)
New-Item C:\look -ItemType Directory -Force | Out-Null
@{ name = $name; repository = $env:GITHUB_REPOSITORY; sha = $env:GITHUB_SHA; token = $env:TOKEN; heartbeat = $env:HEARTBEAT } | ConvertTo-Json | Set-Content C:\look\job.json
Copy-Item look/after-restart.ps1, look/tell.ps1 C:\look
Set-Content $env:HEARTBEAT 'begins'
$action = New-ScheduledTaskAction -Execute (Get-Command pwsh).Source -Argument '-NoProfile -File C:\look\after-restart.ps1'
Register-ScheduledTask -TaskName Look -Trigger (New-ScheduledTaskTrigger -AtStartup) -User SYSTEM -RunLevel Highest -Action $action | Out-Null
Get-CimInstance Win32_OSRecoveryConfiguration | Format-List AutoReboot, DebugInfoType, MiniDumpDirectory | Out-String
