#!/usr/bin/env python3
"""test.py <folder>: tries the trial on a desktop Windows 11 with Secure Boot: restarts, sleep, networks and VPNs."""

import re
import subprocess
import sys
import time

from vm import Machine

machine = Machine(sys.argv[1])
failed = []

# What every task can use. `Site` asks a web server for its page, which says its own name.
COMMON = r"""
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$trial = 'C:\trial\doorman-trial.exe'
$log = 'C:\trial\doorman.txt'
function Site([string]$name, [string[]]$options) { & curl.exe --silent --show-error --max-time 4 --cacert C:\trial\site.crt --ssl-no-revoke @options "https://$name/" 2>&1 | Out-String | ForEach-Object Trim }
function Milliseconds([double]$most, [scriptblock]$test) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $test)) { if ($watch.Elapsed.TotalSeconds -gt $most) { return 'never' }; Start-Sleep -Milliseconds 50 }
    [int]$watch.ElapsedMilliseconds
}
function Install([string]$options) {
    Uninstall
    Remove-Item $log -ErrorAction SilentlyContinue
    New-Service DoormanTrial -BinaryPathName "`"$trial`" service --log $log $options" -StartupType Automatic | Out-Null
    sc.exe failure DoormanTrial reset= 0 actions= restart/1000/restart/1000/restart/1000 | Out-Null
    Start-Service DoormanTrial
}
function Uninstall {
    if (Get-Service DoormanTrial -ErrorAction SilentlyContinue) { Stop-Service DoormanTrial; sc.exe delete DoormanTrial | Out-Null; Start-Sleep 1 }
    & $trial forget
}
function ServiceProcess { Get-Process -Id (Get-CimInstance Win32_Service -Filter "Name = 'DoormanTrial'").ProcessId }
"""


def run(script, seconds=300, quiet=False):
    return machine.run(COMMON + script, seconds, quiet)


def check(what, is_right):
    print(f"{'ok    ' if is_right else 'FAILED'}  {what}", flush=True)
    if not is_right:
        failed.append(what)


def says(script, expected, seconds=60):
    """Whether the last line of what the script says is this."""
    output = run(script, seconds, quiet=True)
    if expected not in output:
        print(f"        {output[-600:]}")
    return expected in output


def title(text):
    print(f"\n== {text}", flush=True)


BOTH = "Site open.test @('--ipv4'); Site open.test @('--ipv6')"


def works(name="open.test"):
    output = run(f"Site {name} @('--ipv4'); Site {name} @('--ipv6')", quiet=True)
    is_right = output.count(f"This is {name}.") == 2
    if not is_right:
        print(f"        {output[-400:]}")
    return is_right


def blocked(name="blocked.test"):
    output = run(f"Site {name} @('--ipv4'); Site {name} @('--ipv6')", quiet=True)
    return "This is" not in output


title("Windows")
machine.install()
run(r"""
$server = 'http://192.168.100.1:8000/file'
'doorman-trial.exe', 'wintun.dll', 'site.crt', 'facts.ps1', 'powershell.msi', 'wireguard.msi', 'openvpn.msi' | ForEach-Object { curl.exe --silent --fail --output "C:\trial\$_" "$server/$_" }
Start-Process msiexec '/i C:\trial\powershell.msi /qn' -Wait
certutil.exe -addstore -f Root C:\trial\site.crt | Out-Null
Get-ChildItem C:\trial | Select-Object Name, Length | Format-Table -AutoSize
""", 600)
run(r"& C:\trial\facts.ps1")
check("sites answer before Doorman runs", works())

title("Doorman, for everything on this PC")
run("Install '--refuse-quic --block-site blocked.test --block-site www.blocked.test'")
time.sleep(2)
check("sites answer over IPv4 and IPv6", works())
check("a blocked site doesn't", blocked())
run(r"Start-Sleep 6; Get-Content $log | Select-Object -Last 8")
run(r"""
"Events of Windows' code integrity about the driver:"
Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-CodeIntegrity/Operational' } -ErrorAction SilentlyContinue | Where-Object Message -match 'wintun' | Select-Object Id, Message -First 5 | Format-List
Get-CimInstance Win32_SystemDriver -Filter "Name = 'wintun'" | Format-List Name, State, PathName
Get-NetConnectionProfile | Format-Table InterfaceAlias, IPv4Connectivity, IPv6Connectivity
""")

title("Networks that change")
for what, cable, is_connected in [("the cable is pulled, Wi-Fi goes on", 1, False), ("the cable is back", 1, True),
                                  ("Wi-Fi is gone, the cable goes on", 2, False), ("Wi-Fi is back", 2, True)]:
    machine.cable(cable, is_connected)
    output = run("Milliseconds 30 { (Site open.test @('--ipv4', '--max-time', '1')) -match 'This is' }", quiet=True)
    check(f"{what}: sites answer after {output} ms", output.isdigit() and int(output) < 15000)
    check("over IPv4 and IPv6", works())
    check("the blocked site stays blocked", blocked())
machine.cable(1, False)
machine.cable(2, False)
time.sleep(3)
check("without any network, nothing answers", not says("Site open.test", "This is"))
machine.cable(1, True)
output = run("Milliseconds 40 { (Site open.test @('--ipv4', '--max-time', '1')) -match 'This is' }", quiet=True)
check(f"a network is back: sites answer after {output} ms", output.isdigit())
machine.cable(2, True)
time.sleep(5)
check("over IPv4 and IPv6", works())

title("Crashes, normal mode")
output = run(r"""
(ServiceProcess).Kill()
"network $(Milliseconds 10 { (Site blocked.test @('--ipv4', '--max-time', '1')) -match 'This is' })"
"Doorman $(Milliseconds 20 { (Site blocked.test @('--ipv4', '--max-time', '1')) -notmatch 'This is' })"
""")
network = re.search(r"network (\d+)", output)
check("the network is back within five seconds", bool(network) and int(network[1]) < 5000)
check("Doorman is back too", blocked() and works())

title("The power fails")
machine.qmp("system_reset")
machine.wait_until_ready(600)
time.sleep(5)
check("Doorman runs again, before anyone logs in", says("(Get-Service DoormanTrial).Status", "Running"))
check("sites answer", works())
check("the blocked site stays blocked", blocked())
run(r"Get-Content $log | Select-String 'ready|problem' | Select-Object -Last 4")

title("Sleep")
run("powercfg.exe /availablesleepstates")
run("powercfg.exe /hibernate on; schtasks.exe /create /f /tn Sleep /sc once /st 23:59 /ru SYSTEM /tr 'shutdown.exe /h' | Out-Null; schtasks.exe /run /tn Sleep | Out-Null", quiet=True)
try:
    machine.process.wait(180)  # it has written its memory to the disk
    print("        asleep")
    machine.start()
    machine.wait_until_ready(400)
    time.sleep(3)
    output = run("Milliseconds 30 { (Site open.test @('--ipv4', '--max-time', '1')) -match 'This is' }", quiet=True)
    check(f"after waking up, sites answer after {output} ms", output.isdigit() and int(output) < 15000)
    check("the same Doorman still runs", not says("Get-Content $log | Select-String '^ready' | Measure-Object | ForEach-Object Count", "3"))
    check("the blocked site stays blocked", blocked())
except subprocess.TimeoutExpired:
    machine.picture("no-sleep")
    check("Windows goes to sleep", False)

title("Strict mode")
run("Install '--strict --refuse-quic --block-site blocked.test --block-site www.blocked.test'")
time.sleep(2)
check("sites answer", works())
check("the blocked site doesn't", blocked())
run("sc.exe failure DoormanTrial reset= 0 actions= '\"\"' | Out-Null; Set-Service DoormanTrial -StartupType Disabled; (ServiceProcess).Kill(); Start-Sleep 1", quiet=True)
check("after a crash without a new start, nothing gets out", not works() and blocked())
machine.qmp("system_reset")
machine.wait_until_ready(600)
check("not even after a restart of Windows", not works() and blocked())
run("Set-Service DoormanTrial -StartupType Automatic; Start-Service DoormanTrial; Start-Sleep 2")
check("Doorman brings the network back", works() and blocked())
run("Uninstall")
check("without Doorman, everything is as before", works() and works("blocked.test"))

print(f"\n{len(failed)} failed")
for what in failed:
    print(f"        {what}")
sys.exit(bool(failed))
