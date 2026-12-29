$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'

function Cost($when) {
    "`n=================== $when"
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File look\cost.ps1 2>&1
}

# What the switch "Metered connection" in the settings does.
function Set-Metered($adapter, $cost) {
    $guid = (Get-NetAdapter $adapter).InterfaceGuid
    "$adapter $guid gets the cost $cost"
    [Microsoft.Win32.Registry]::LocalMachine.CreateSubKey("SOFTWARE\Microsoft\DusmSvc\Profiles\$guid\*").SetValue('UserCost', $cost, 'DWord')
    Restart-Service DusmSvc -Force
    Start-Sleep 4
}

Get-Service DusmSvc, Wcmsvc, netprofm, NlaSvc | Format-Table Name, Status, StartType
Get-NetAdapter | Format-Table Name, InterfaceDescription, InterfaceGuid, Status, MediaType, PhysicalMediaType | Out-String -Width 200
$main = (Get-NetRoute 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1).InterfaceAlias
Cost 'as it is'
Set-Metered $main 2
Cost 'metered'
$rules = "$env:RUNNER_TEMP\look.rules"
Set-Content $rules 'allow * *'
$log = "$env:RUNNER_TEMP\look.log"
$doorman = Start-Process target\debug\doorman.exe "--rules $rules run" -PassThru -NoNewWindow -RedirectStandardOutput $log
try {
    Start-Sleep 8
    Cost 'metered, with Doorman'
    Set-Metered Doorman 2
    Cost 'metered, with Doorman, whose adapter is metered too'
    Start-Sleep 5
    Cost 'the same a moment later'
    Get-NetAdapter Doorman | Format-List *Media*, *Type*
} finally {
    Stop-Process $doorman
}
Start-Sleep 4
Cost 'after Doorman'
exit 0
