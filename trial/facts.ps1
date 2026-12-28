# What kind of Windows this is, as far as it matters for drivers.
$windows = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
"$((Get-CimInstance Win32_OperatingSystem).Caption), $($windows.DisplayVersion), build $($windows.CurrentBuild).$($windows.UBR)"
$processor = Get-CimInstance Win32_Processor | Select-Object -First 1
"$($processor.Name), $env:NUMBER_OF_PROCESSORS processors, $([int]((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)) GB"
"Secure Boot: $(try { Confirm-SecureBootUEFI } catch { $_.Exception.Message })"

$guard = Get-CimInstance -Namespace root/Microsoft/Windows/DeviceGuard -ClassName Win32_DeviceGuard
"Virtualization-based security: $($guard.VirtualizationBasedSecurityStatus) (2 is running)"
"Its services: $($guard.SecurityServicesRunning) (2 is Memory Integrity)"
"Code integrity for the kernel: $($guard.CodeIntegrityPolicyEnforcementStatus) (2 is enforced, 1 only watches)"

'Policies for code:'
$policies = (citool.exe --list-policies --json | ConvertFrom-Json).Policies
$policies | Format-Table FriendlyName, PolicyID, IsEnforced, IsAuthorized, IsOnDisk -AutoSize | Out-String -Width 200
foreach ($policy in @{ 'only watches' = '784C4414-79F4-4C32-A6A5-F0FB42A51D0D'; 'enforces' = '8F9CB695-5D48-48D6-A329-7202B44607E3' }.GetEnumerator()) {
    $found = $policies | Where-Object PolicyID -eq $policy.Value
    "The driver policy that $($policy.Key): $(if ($found) { "enforced $($found.IsEnforced), authorized $($found.IsAuthorized)" } else { 'not here' })"
}

'Network adapters:'
Get-NetAdapter | Format-Table Name, InterfaceDescription, Status, LinkSpeed -AutoSize | Out-String -Width 200
Get-NetRoute -DestinationPrefix '0.0.0.0/0', '::/0' -ErrorAction SilentlyContinue | Format-Table -AutoSize | Out-String
"Windows Firewall: $((Get-NetFirewallProfile | ForEach-Object { "$($_.Name) $($_.Enabled)" }) -join ', ')"
