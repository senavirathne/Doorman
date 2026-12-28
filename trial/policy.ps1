# policy.ps1: does Windows load Wintun's driver if it only accepts drivers that Microsoft has tested? GitHub's machines only
# watch for others. So this enforces a policy of its own, which is stricter, and tries another one that forbids the driver.
. $PSScriptRoot/common.ps1
$folder = "$out/policy"
New-Item $folder -ItemType Directory -Force | Out-Null

function Install-Policy([string]$xml, [string]$name) {
    $id = ((Set-CIPolicyIdInfo -FilePath $xml -PolicyName $name -ResetPolicyID) -split ' ')[-1]
    ConvertFrom-CIPolicy -XmlFilePath $xml -BinaryFilePath "$folder/$id.cip" | Out-Null
    $result = citool.exe --update-policy "$folder/$id.cip" --json | ConvertFrom-Json
    if ($result.OperationResult) { throw "the policy can't be used: $($result.OperationResult)" }
    $state = (citool.exe --list-policies --json | ConvertFrom-Json).Policies | Where-Object { "{$($_.PolicyID)}" -eq $id }
    Write-Host "        $name`: enforced $($state.IsEnforced), authorized $($state.IsAuthorized)"
    $id
}

# Installs and loads the driver anew. Returns whether that works.
function Test-Driver {
    & $trial remove-driver 2>&1 | Out-Null
    $process = Start-Process $trial 'world', 100, 5, 60 -PassThru -NoNewWindow -RedirectStandardOutput "$out/policy.txt" -RedirectStandardError "$out/policy-errors.txt"
    $isLoaded = Wait-Until 20 { $process.HasExited -or (Select-String -Quiet '^ready' "$out/policy.txt") }
    $isLoaded = $isLoaded -and -not $process.HasExited -and (Get-Site direct.test) -eq 'This is direct.test.'
    if (-not $isLoaded) { Get-Content "$out/policy-errors.txt" | ForEach-Object { Write-Host "        $_" } }
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    Start-Sleep 1
    $isLoaded
}

function Show-Events([datetime]$start) {
    $events = Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-CodeIntegrity/Operational'; StartTime = $start } -ErrorAction SilentlyContinue
    $about = @($events | Where-Object Message -match 'wintun')
    Write-Host "        events of code integrity: $(@($events).Count), about Wintun: $($about.Count)$(if ($about) { ", such as $($about[0].Id): $($about[0].Message.Substring(0, [math]::Min(230, $about[0].Message.Length)))" })"
    $about
}

Write-Host '== As this machine is: the driver policy of April 2026 watches'
$start = Get-Date
Check 'the driver loads' { Test-Driver }
Start-Sleep 2
$noted = Show-Events $start
Check 'the policy has no objection' { -not ($noted | Where-Object Id -in 3076, 3077) } # would block, has blocked

Write-Host '== Only tested drivers, enforced'
$xml = "$folder/tested.xml"
Copy-Item "$env:SystemRoot/schemas/CodeIntegrity/ExamplePolicies/DefaultWindows_Enforced.xml" $xml
Set-RuleOption -FilePath $xml -Option 0 -Delete # programs may be anything, this is only about drivers
Set-RuleOption -FilePath $xml -Option 2 # Required: WHQL
Set-RuleOption -FilePath $xml -Option 3 -Delete # it doesn't only watch
Set-RuleOption -FilePath $xml -Option 16 # at once, without a new start of Windows
$tested = Install-Policy $xml 'Only tested drivers'
$start = Get-Date
Check 'the driver loads' { Test-Driver }
Start-Sleep 2
$null = Show-Events $start

Write-Host '== The counter-check: a policy that forbids this driver'
$driver = Get-ChildItem "$env:SystemRoot/System32/DriverStore/FileRepository/wintun*/wintun.sys", "$env:SystemRoot/System32/drivers/wintun.sys" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $driver) {
    $process = Start-Trial world 'world', 100, 5, 60
    $driver = Get-ChildItem "$env:SystemRoot/System32/DriverStore/FileRepository/wintun*/wintun.sys" | Select-Object -First 1
    Copy-Item $driver "$folder/wintun.sys"; $driver = Get-Item "$folder/wintun.sys"
    $process.Kill(); $process.WaitForExit(); Start-Sleep 1
}
Write-Host "        $driver, signed by $((Get-AuthenticodeSignature $driver).SignerCertificate.Subject)"
$xml = "$folder/forbidden.xml"
Copy-Item "$env:SystemRoot/schemas/CodeIntegrity/ExamplePolicies/AllowAll.xml" "$folder/all.xml"
Set-ItemProperty "$folder/all.xml" IsReadOnly $false
# These commands only understand each other in the PowerShell that belongs to Windows.
powershell.exe -NoProfile -Command @"
    `$rules = New-CIPolicyRule -DriverFilePath '$driver' -Level Hash -Deny
    Merge-CIPolicy -PolicyPaths '$folder\all.xml' -Rules `$rules -OutputFilePath '$xml' | Out-Null
"@
Set-RuleOption -FilePath $xml -Option 0 -Delete
Set-RuleOption -FilePath $xml -Option 3 -Delete
Set-RuleOption -FilePath $xml -Option 16
$forbidden = Install-Policy $xml 'Not this driver'
$start = Get-Date
Check 'the driver does not load' { -not (Test-Driver) }
Start-Sleep 2
$null = Show-Events $start

foreach ($id in $tested, $forbidden) { citool.exe --remove-policy $id --json | Out-Null }
exit $script:failed
