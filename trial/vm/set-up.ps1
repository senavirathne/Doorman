# Runs once in the new Windows: from now on, the tests can give it tasks. SetupComplete.cmd starts this. The first login does
# so too, for the case that Windows has left that out.
if (Test-Path C:\trial\agent.ps1) { exit }
Start-Transcript C:\set-up.txt
New-Item C:\trial -ItemType Directory -Force | Out-Null
Copy-Item "$PSScriptRoot\agent.ps1" C:\trial

# The network card for the tasks has a network of its own, which no test touches.
$card = Get-NetAdapter | Where-Object MacAddress -eq '52-54-00-00-00-00'
Rename-NetAdapter $card.Name Tasks
Rename-NetAdapter (Get-NetAdapter | Where-Object MacAddress -eq '52-54-00-00-00-01').Name Ethernet
Rename-NetAdapter (Get-NetAdapter | Where-Object MacAddress -eq '52-54-00-00-00-02').Name Wi-Fi
Set-NetIPInterface Wi-Fi -InterfaceMetric 50 # the cable comes first, as on a real PC
Set-NetIPInterface Ethernet -InterfaceMetric 25
New-NetIPAddress -InterfaceAlias Tasks -IPAddress 192.168.100.2 -PrefixLength 24 | Out-Null
Disable-NetAdapterBinding Tasks -ComponentID ms_tcpip6

'standby-timeout-ac', 'monitor-timeout-ac', 'disk-timeout-ac' | ForEach-Object { powercfg.exe /change $_ 0 }
$action = New-ScheduledTaskAction powershell.exe '-NoProfile -ExecutionPolicy Bypass -File C:\trial\agent.ps1'
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit 0 -RestartCount 99 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask Agent -Action $action -Trigger (New-ScheduledTaskTrigger -AtStartup) -User SYSTEM -RunLevel Highest -Settings $settings
Start-ScheduledTask Agent
