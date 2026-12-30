import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
DOORMAN = "& 'C:\\Program Files\\Doorman\\doorman.exe'"
lab.run("""
wevtutil.exe sl Microsoft-Windows-DNS-Client/Operational /e:true
"Smart App Control: $((Get-ItemProperty HKLM:\\SYSTEM\\CurrentControlSet\\Control\\CI\\Policy -ErrorAction SilentlyContinue).VerifiedAndReputablePolicyState) (0 off, 1 on, 2 trial)"
Get-MpComputerStatus -ErrorAction SilentlyContinue | Format-List AMRunningMode, RealTimeProtectionEnabled, IoavProtectionEnabled, NISEnabled
Get-MpPreference -ErrorAction SilentlyContinue | Format-List MAPSReporting, CloudBlockLevel, CloudExtendedTimeout, SubmitSamplesConsent
""", 60)
WAITING = """
$end = (Get-Date).AddSeconds(8)
while ((Get-Date) -lt $end) {
    Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.State -in 'SynSent', 'Established', 'CloseWait' -and $_.RemoteAddress -notin '127.0.0.1', '192.168.100.1' } |
        ForEach-Object { "$($_.State) $((Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).Name) $($_.LocalAddress):$($_.LocalPort) $($_.RemoteAddress):$($_.RemotePort)" }
    Start-Sleep -Milliseconds 700
} | Sort-Object -Unique
"""
for state in "on", "off":
    print(f"\n==== Doorman is {state}")
    lab.run(f"{DOORMAN} {state}; Start-Sleep 3; ipconfig.exe /flushdns | Out-Null; wevtutil.exe cl Microsoft-Windows-DNS-Client/Operational", 30, quiet=True)
    start = time.time()
    t.as_person(f"block C:\\Windows\\System32\\{'ping' if state == 'on' else 'where'}.exe")
    lab.run("""
    $command = (Get-Process doorman | Where-Object SessionId -gt 0).StartTime
    $output = foreach ($i in 1..70) { $dialog = Get-Process doorman-approval -ErrorAction SilentlyContinue; if ($dialog) { "the dialog's program came after $([int]($dialog.StartTime - $command).TotalMilliseconds) ms"; break }; Start-Sleep -Milliseconds 500
        if ($i -eq 4) {
            Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.State -in 'SynSent', 'Established', 'CloseWait' -and $_.RemoteAddress -notin '127.0.0.1', '192.168.100.1' } |
                ForEach-Object { "$($_.State) $((Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).Name) $($_.LocalAddress):$($_.LocalPort) $($_.RemoteAddress):$($_.RemotePort)" }
            foreach ($process in Get-Process doorman, consent, smartscreen, MsMpEng, MpDefenderCoreService -ErrorAction SilentlyContinue) { "$($process.Name) $($process.Id): $(($process.Threads | Group-Object WaitReason | ForEach-Object { "$($_.Count) $($_.Name)" }) -join ', ')" }
        }
    }
    $output
    Get-WinEvent Microsoft-Windows-DNS-Client/Operational -ErrorAction SilentlyContinue | Where-Object { $_.TimeCreated -gt $command } | Sort-Object TimeCreated | Select-Object -First 40 | ForEach-Object { "$([int]($_.TimeCreated - $command).TotalMilliseconds) ms $($_.Id) $((Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).Name) $($_.Message -replace '\\s+', ' ')".Substring(0, 160) }
    foreach ($log in 'Microsoft-Windows-CodeIntegrity/Operational', 'Microsoft-Windows-Windows Defender/Operational', 'Microsoft-Windows-AppLocker/EXE and DLL', 'System', 'Application') {
        Get-WinEvent $log -MaxEvents 15 -ErrorAction SilentlyContinue | Where-Object { $_.TimeCreated -gt $command } | ForEach-Object { "$log $([int]($_.TimeCreated - $command).TotalMilliseconds) ms $($_.Id) $($_.Message -replace '\\s+', ' ')" }
    }
    """, 100)
    lab.key("esc")
    time.sleep(2)
    t.says()
    time.sleep(20)
print("THE END")
