#!/usr/bin/env python3
"""test.py <folder> <networks|power|vpn|vpn-app|integrity>: tries the trial on a desktop Windows 11 with Secure Boot."""

import hashlib
import re
import subprocess
import sys
import time

from vm import HERE, Machine

work, part = sys.argv[1:]
machine = Machine(work)
failed = []

# What every task can use. `Site` asks a web server for its page, which says its own name.
COMMON = r"""
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$trial = 'C:\trial\doorman-trial.exe'
$log = 'C:\trial\doorman.txt'
function Site([string]$name, [string[]]$options, [string]$app = 'curl.exe') { & $app --silent --show-error --max-time 4 --cacert C:\trial\site.crt --ssl-no-revoke @options "https://$name/" 2>&1 | Out-String | ForEach-Object Trim }
function Milliseconds([double]$most, [scriptblock]$test) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $test)) { if ($watch.Elapsed.TotalSeconds -gt $most) { return 'never' }; Start-Sleep -Milliseconds 50 }
    [int]$watch.ElapsedMilliseconds
}
function Install([string]$options) {
    Uninstall
    Remove-Item $log -ErrorAction SilentlyContinue
    New-Service DoormanTrial -BinaryPathName "`"$trial`" service --log $log $options" -StartupType Automatic -DependsOn BFE | Out-Null
    sc.exe config DoormanTrial group= NetworkProvider | Out-Null  # so it starts early, right after Windows' filter
    sc.exe failure DoormanTrial reset= 0 actions= restart/1000/restart/1000/restart/1000 | Out-Null
    Start-Service DoormanTrial
}
function Uninstall {
    if (Get-Service DoormanTrial -ErrorAction SilentlyContinue) { Stop-Service DoormanTrial; sc.exe delete DoormanTrial | Out-Null; Start-Sleep 1 }
    & $trial forget
    Remove-Item C:\trial\vpn-servers.txt -ErrorAction SilentlyContinue
}
function ServiceProcess { Get-Process -Id (Get-CimInstance Win32_Service -Filter "Name = 'DoormanTrial'").ProcessId }
"""


GET_TRIAL = r"""
Stop-Process -Name doorman-trial -Force -ErrorAction SilentlyContinue
Start-Sleep 1
curl.exe --silent --show-error --fail --output $trial http://192.168.100.1:8000/doorman-trial.exe
(Get-FileHash $trial).Hash
"""


def get_trial():
    """The newest one. Windows keeps the old file while it runs."""
    expected = hashlib.sha256((machine.work / "files/doorman-trial.exe").read_bytes()).hexdigest().upper()
    if expected not in run(GET_TRIAL):
        sys.exit("Windows has another version of the trial")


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


def works(name="open.test"):
    output = run(f"Site {name} @('--ipv4'); Site {name} @('--ipv6')", quiet=True)
    is_right = output.count(f"This is {name}.") == 2
    if not is_right:
        print(f"        {output[-400:]}")
    return is_right


def blocked(name="blocked.test"):
    output = run(f"Site {name} @('--ipv4'); Site {name} @('--ipv6')", quiet=True)
    return "This is" not in output


def until_sites_answer(seconds, name="open.test", after=""):
    """How many milliseconds that takes, or "never". If something has to be done before, its time counts too."""
    output = run(f"""
    $begin = [Diagnostics.Stopwatch]::StartNew()
    {after}
    $time = Milliseconds {seconds} {{ (Site {name} @('--ipv4', '--max-time', '2')) -match 'This is' }}
    if ($time -eq 'never') {{ $time }} else {{ [int]$begin.ElapsedMilliseconds }}
    """, quiet=True)
    return output.splitlines()[-1].strip() if output else "never"


# Copies of curl.exe. Doorman blocks the first, and Windows' own firewall the second.
BLOCKED_APP, APP_OF_FIREWALL = r"C:\trial\blocked.exe", r"C:\trial\firewall.exe"


def doorman(options=""):
    """Installs it, or installs it again with other options."""
    return f"Install '--refuse-quic --block-site blocked.test --block-site www.blocked.test --block-app {BLOCKED_APP} {options}'; Start-Sleep 2"


CODE_INTEGRITY = r"""
"Events of Windows' code integrity about the driver:"
Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-CodeIntegrity/Operational' } -ErrorAction SilentlyContinue | Where-Object Message -match 'wintun' | Select-Object Id, Message -First 5 | Format-List
"""


def set_up():
    title("Windows")
    machine.install()
    run(r"""
    'wintun.dll', 'site.crt', 'facts.ps1', 'powershell.zip', 'wireguard.msi', 'openvpn.msi' | ForEach-Object { curl.exe --silent --fail --output "C:\trial\$_" "http://192.168.100.1:8000/$_" }
    Expand-Archive C:\trial\powershell.zip C:\trial\powershell
    Copy-Item C:\Windows\System32\curl.exe C:\trial\blocked.exe
    Copy-Item C:\Windows\System32\curl.exe C:\trial\firewall.exe
    New-NetFirewallRule -DisplayName 'Test block' -Direction Outbound -Program C:\trial\firewall.exe -Action Block | Out-Null
    certutil.exe -addstore -f Root C:\trial\site.crt | Out-Null
    """, 600)
    get_trial()
    run(r"& C:\trial\facts.ps1")
    check("sites answer before Doorman runs", works())

    title("Doorman, for everything on this PC")
    run(doorman())
    check("sites answer over IPv4 and IPv6", works())
    check("a blocked site doesn't", blocked())
    check("a blocked app gets nowhere", not answers("open.test", BLOCKED_APP))
    check("an app that Windows' own firewall blocks doesn't either", not answers("open.test", APP_OF_FIREWALL))
    output = run("ping.exe -n 3 -4 open.test; ping.exe -n 3 -6 open.test; tracert.exe -d -h 4 -w 1000 203.0.113.10")
    check("ping works over IPv4 and IPv6", output.count("Received = 3") == 2)
    run(r"Start-Sleep 6; Get-Content $log | Select-Object -Last 8")
    run(CODE_INTEGRITY + r"""
    Get-CimInstance Win32_SystemDriver -Filter "Name = 'wintun'" | Format-List Name, State, PathName
    Get-NetConnectionProfile | Format-Table InterfaceAlias, IPv4Connectivity, IPv6Connectivity
    """)


def clean_up():
    """Another test has used this Windows before."""
    machine.connect()
    machine.qmp("system_reset")
    machine.wait_until_ready(600)
    time.sleep(10)
    subprocess.run([f"{HERE}/place.sh", "2", "2"], check=True)
    for number in 1, 2:
        machine.cable(number, False)
        machine.cable(number, True)
    run(r"""
    rasdial.exe Company /disconnect | Out-Null
    Stop-Process -Name openvpn, server -Force -ErrorAction SilentlyContinue
    Copy-Item C:\Windows\System32\curl.exe C:\trial\blocked.exe
    Copy-Item C:\Windows\System32\curl.exe C:\trial\firewall.exe
    if (-not (Get-NetFirewallRule -DisplayName 'Test block' -ErrorAction SilentlyContinue)) { New-NetFirewallRule -DisplayName 'Test block' -Direction Outbound -Program C:\trial\firewall.exe -Action Block | Out-Null }
    foreach ($tunnel in 'full', 'halves', 'company') { & 'C:\Program Files\WireGuard\wireguard.exe' /uninstalltunnelservice $tunnel | Out-Null }
    Uninstall
    """)
    get_trial()
    run(doorman() + "; Start-Sleep 3")
    check("Doorman works in the Windows of the test before", works() and blocked())
    check("an app that Windows' own firewall blocks gets nowhere", not answers("open.test", APP_OF_FIREWALL))


# What happens, and whether the cable and Wi-Fi are connected then.
CHANGES = [
    ("the cable is pulled, Wi-Fi goes on", (False, True)),
    ("the cable is back", (True, True)),
    ("Wi-Fi is gone, the cable goes on", (True, False)),
    ("both are gone", (False, False)),
    ("the cable is back alone", (True, False)),
    ("Wi-Fi is back too", (True, True)),
]


def change(cables):
    """How many milliseconds it takes until a site answers, or "never"."""
    for number, is_connected in enumerate(cables, 1):
        machine.cable(number, is_connected)
    return until_sites_answer(30 if any(cables) else 5)


def move(place, name="open.test"):
    """Takes this PC to another place, with Wi-Fi alone. Returns how long it takes until a site answers there."""
    machine.cable(1, False)
    machine.cable(2, False)
    subprocess.run([f"{HERE}/place.sh", "2", str(place)], check=True)
    machine.cable(2, True)
    return until_sites_answer(60, name)


def test_networks():
    title("The own network, and connections from outside")
    check("a device in the own network answers over IPv4 and IPv6", neighbor(1))
    run(r"""
    $address = (Get-NetIPAddress -InterfaceAlias Ethernet -AddressFamily IPv4).IPAddress
    Copy-Item $trial C:\trial\server.exe
    New-NetFirewallRule -DisplayName 'Test server' -Direction Inbound -Program C:\trial\server.exe -Action Allow | Out-Null
    Start-Process C:\trial\server.exe "serve $address" -WindowStyle Hidden
    Start-Sleep 2
    """)
    address = run("(Get-NetIPAddress -InterfaceAlias Ethernet -AddressFamily IPv4).IPAddress", quiet=True)
    page = subprocess.run(["curl", "-s", "-m", "5", "-H", "Host: this-pc.test", f"http://{address}/"], capture_output=True, text=True).stdout
    check("someone else reaches a server on this PC", page == "This is this-pc.test.")

    title("Networks that change")
    run("Uninstall")
    move(4)
    moved_alone = move(5)
    move(2)
    change((True, True))
    alone = [change(cables) for _, cables in CHANGES]
    run(doorman())
    for (what, cables), before in zip(CHANGES, alone):
        after = change(cables)
        if any(cables):
            check(f"{what}: sites answer after {after} ms, without Doorman after {before} ms", after.isdigit() and int(after) < 15000)
            check("over IPv4 and IPv6", works())
            check("the blocked site stays blocked", blocked())
        else:
            check(f"{what}: nothing answers", after == "never")

    look_closer("the cable is pulled, Wi-Fi goes on", (False, True))
    look_closer("the cable is back", (True, True))
    look_closer("Wi-Fi is gone, the cable goes on", (True, False))

    title("Another place, with a network that is new")
    time_needed = move(3)
    check(f"sites answer after {time_needed} ms, without Doorman after {moved_alone} ms", time_needed.isdigit())
    time.sleep(3)
    check("over IPv4 and IPv6", works())
    check("the blocked site stays blocked", blocked())
    check("a device there answers over IPv4 and IPv6", neighbor(3))
    run("Get-NetIPAddress -InterfaceAlias Wi-Fi | Format-Table IPAddress, PrefixLength; Get-Content $log | Select-String 'problem' | Select-Object -Last 5")


def look_closer(what, cables):
    """Shows who asks whom after a change."""
    title(f"A closer look: {what}")
    log = "Microsoft-Windows-DNS-Client/Operational"
    run(f"wevtutil.exe set-log {log} /enabled:true /quiet:true; wevtutil.exe clear-log {log}")
    dump = subprocess.Popen(["sudo", "timeout", "7", "tcpdump", "-i", "any", "-n", "-tt", "(port 53 or port 443) and not net 192.168.100.0/24"],
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    time.sleep(1)
    start = time.time()
    print(f"        sites answer after {change(cables)} ms")
    for line in dump.communicate()[0].splitlines()[:28]:
        moment, _, rest = line.partition(" ")
        if moment.replace(".", "").isdigit():
            print(f"        {float(moment) - start:6.3f} s  {rest[:150]}")
    run(f"""
    'What Windows says:'
    Get-WinEvent -FilterHashtable @{{ LogName = '{log}' }} | Where-Object Message -match 'open.test' | Sort-Object TimeCreated | Select-Object -First 26 | ForEach-Object {{
        $text = "$($_.TimeCreated.ToString('ss.fff')) $($_.Id) $($_.Message -replace '\\s+', ' ')"
        $text.Substring(0, [math]::Min(190, $text.Length))
    }}
    Get-Content $log | Select-String '^network' | Select-Object -Last 4
    """)


def neighbor(place):
    """Whether the router there answers. Doorman has nothing to do with that."""
    addresses = f"10.{place}.0.1", f"[fd0{place}::1]"
    output = run("; ".join(f"curl.exe --silent --show-error --max-time 4 'http://{address}/' 2>&1" for address in addresses), quiet=True)
    is_right = all(f"This is {address}." in output for address in addresses)
    if not is_right:
        print(f"        {output[-300:]}")
    return is_right


def seconds_until_desktop():
    """Starts Windows again, and returns how long it takes."""
    run("shutdown.exe /r /t 3")
    machine.wait_until_ready(600)
    script = """
    while (-not ($desktop = Get-Process explorer -ErrorAction SilentlyContinue | Sort-Object StartTime | Select-Object -First 1)) { Start-Sleep 1 }
    '{0:0.0}' -f ($desktop.StartTime - (Get-CimInstance Win32_OperatingSystem).LastBootUpTime).TotalSeconds
    """
    return float(run(script, 200, quiet=True).splitlines()[-1])


def test_power():
    title("The start of Windows")
    with_doorman, without = [], []
    for times, what in (with_doorman, doorman()), (without, "Uninstall"), (with_doorman, doorman()), (without, "Uninstall"):
        run(what)
        times.append(seconds_until_desktop())
    difference = min(with_doorman) - min(without)
    check(f"the desktop is there after {with_doorman} s, without Doorman after {without} s", difference < 5)
    run(doorman())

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
    check("Doorman runs again", says("(Get-Service DoormanTrial).Status", "Running"))
    run("""
    $desktop = Get-Process explorer -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($desktop) { "It started $([int]($desktop.StartTime - (ServiceProcess).StartTime).TotalSeconds) s before the desktop" } else { 'Nobody has logged in yet' }
    """)
    check("sites answer", works())
    check("the blocked site stays blocked", blocked())
    run(r"Get-Content $log | Select-String 'ready|problem' | Select-Object -Last 4")

    title("Sleep")
    run("powercfg.exe /availablesleepstates")
    before = run("(ServiceProcess).Id", quiet=True)
    # The task only starts the sleep a moment later, so that this one can still answer.
    run("powercfg.exe /hibernate on; schtasks.exe /create /f /tn Sleep /sc once /st 23:59 /ru SYSTEM "
        "/tr 'cmd.exe /c ping.exe -n 6 127.0.0.1 & shutdown.exe /h' | Out-Null; schtasks.exe /run /tn Sleep | Out-Null", quiet=True)
    try:
        machine.process.wait(240)  # it has written its memory to the disk
        print("        asleep")
        machine.start()
        machine.wait_until_awake(400)
        output = until_sites_answer(30)
        check(f"after waking up, sites answer after {output} ms", output.isdigit() and int(output) < 15000)
        check("over IPv4 and IPv6", works())
        check("the same Doorman still runs", run("(ServiceProcess).Id", quiet=True) == before)
        check("the blocked site stays blocked", blocked())
    except subprocess.TimeoutExpired:
        machine.picture("no-sleep")
        check("Windows goes to sleep", False)

    title("Strict mode")
    run(doorman("--strict"))
    check("sites answer", works())
    check("the blocked site doesn't", blocked())
    run("sc.exe failure DoormanTrial reset= 0 actions= '\"\"' | Out-Null; Set-Service DoormanTrial -StartupType Disabled; (ServiceProcess).Kill(); Start-Sleep 1", quiet=True)
    check("after a crash without a new start, nothing gets out", is_closed())
    run("shutdown.exe /r /t 3")
    machine.wait_until_ready(600)
    check("not even after a restart of Windows", is_closed())
    machine.qmp("system_reset")
    machine.wait_until_ready(600)
    check("not even after a power failure", is_closed())
    run("Set-Service DoormanTrial -StartupType Automatic; Start-Service DoormanTrial; Start-Sleep 2")
    check("Doorman brings the network back", works() and blocked())
    run("Uninstall")
    check("without Doorman, everything is as before", works() and works("blocked.test"))


def is_closed():
    """Whether nothing gets out while Doorman doesn't run."""
    state = run("(Get-Service DoormanTrial).Status", quiet=True)
    if state != "Stopped":
        print(f"        Doorman: {state}")
    return state == "Stopped" and not works() and blocked()


def test_integrity():
    title("The driver policy that enforces")
    run(r"""
    # Windows has it on its disk, and switches it on after a hundred hours in which it has found no old driver.
    $folder = 'C:\Windows\System32\CodeIntegrity\CIPolicies'
    $name = '{8F9CB695-5D48-48D6-A329-7202B44607E3}.cip'
    Copy-Item "$folder\Reserved\$name" C:\trial
    citool.exe --update-policy "C:\trial\$name" --json
    if (-not (Test-Path "$folder\Active\$name")) { 'So the file goes to the others by hand.'; Copy-Item "C:\trial\$name" "$folder\Active" }
    Get-ChildItem "$folder\Active" | Format-Table Length, Name
    shutdown.exe /r /t 3
    """)
    machine.wait_until_ready(900)
    run(r"& C:\trial\facts.ps1")
    enforced = "(citool.exe --list-policies --json | ConvertFrom-Json).Policies | Where-Object PolicyID -eq '8F9CB695-5D48-48D6-A329-7202B44607E3' | ForEach-Object IsEnforced"
    check("Windows enforces it", says(enforced, "True", 300))
    check_driver()
    run("Uninstall; & $trial remove-driver")
    run(doorman())
    print("        after a new installation:")
    check_driver()

    title("Memory Integrity")
    # If Windows doesn't start then, this must not be because of Doorman.
    run(r"""
    Uninstall
    & $trial remove-driver
    $guard = 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard'
    $integrity = "$guard\Scenarios\HypervisorEnforcedCodeIntegrity"
    New-Item $integrity -Force | Out-Null
    Set-ItemProperty $guard EnableVirtualizationBasedSecurity 1
    Set-ItemProperty $guard RequirePlatformSecurityFeatures 1
    Set-ItemProperty $integrity Enabled 1
    shutdown.exe /r /t 3
    """)
    try:
        machine.wait_until_ready(900)
    except TimeoutError:
        print("        In this virtual machine, Windows doesn't start with it, even without Doorman.")
        return
    run(r"& C:\trial\facts.ps1")
    run(doorman())
    check_driver()


def check_driver():
    check("Wintun's driver runs", says("(Get-CimInstance Win32_SystemDriver -Filter \"Name = 'wintun'\").State", "Running"))
    check("sites answer", works())
    check("the blocked site doesn't", blocked())
    run(CODE_INTEGRITY)


def leaks(seconds, during):
    """What leaves the cable towards the sites, other than through the VPN, while something happens."""
    dump = subprocess.Popen(["sudo", "timeout", str(seconds), "tcpdump", "-i", "tap1", "-n", "-l",
                             "(host 203.0.113.10 or host 2001:db8::10 or host 198.51.100.10) and not arp"
                             " and not net 10.7.0.0/24 and not net fd07::/64"],  # Linux also shows what it has decrypted
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    time.sleep(1)
    during()
    return [line for line in dump.communicate()[0].splitlines() if line]


def wireguard(settings):
    """How to start and end it."""
    program = r"& 'C:\Program Files\WireGuard\wireguard.exe'"
    return (f"{program} /installtunnelservice C:\\trial\\{settings}.conf | Out-Null",
            f"{program} /uninstalltunnelservice {settings} | Out-Null; Start-Sleep 4")


def openvpn(settings):
    return (f"Start-Process 'C:\\Program Files\\OpenVPN\\bin\\openvpn.exe' '--config C:\\trial\\{settings}.ovpn --log C:\\trial\\openvpn.txt' -WindowStyle Hidden; "
            "$null = Milliseconds 25 { Select-String -Quiet 'Initialization Sequence Completed' C:\\trial\\openvpn.txt -ErrorAction SilentlyContinue }",
            "Stop-Process -Name openvpn -Force; Start-Sleep 4; Remove-Item C:\\trial\\openvpn.txt")


IKEV2 = ("rasdial.exe Company", "rasdial.exe Company /disconnect | Out-Null; Start-Sleep 3")


def check_vpn(what, is_right):
    """A failure shows what could explain it."""
    check(what, is_right)
    if not is_right:
        run(r"""
        $watch = Start-Process $trial 'filter', '--watch', '--seconds', 7 -RedirectStandardOutput C:\trial\watch.txt -PassThru -WindowStyle Hidden
        Start-Sleep 1
        Site only-vpn.test
        $watch.WaitForExit()
        Get-Content C:\trial\watch.txt | Select-String '^blocked' | Select-Object -First 8
        Get-Content $log, C:\trial\openvpn.txt -Tail 8 -ErrorAction SilentlyContinue
        Get-NetIPInterface -ConnectionState Connected | Format-Table ifIndex, InterfaceAlias, AddressFamily, InterfaceMetric
        Get-NetRoute | Where-Object { $_.DestinationPrefix -match '/[0-3]$|^203' } | Format-Table ifIndex, DestinationPrefix, NextHop, RouteMetric
        """)


def check_through_vpn(when, after=""):
    time_needed = until_sites_answer(25, "only-vpn.test", after)
    check_vpn(f"{when}: sites answer through the VPN after {time_needed} ms", time_needed.isdigit())
    check("the blocked site doesn't", not answers("blocked.test"))
    check_no_leaks()


def check_no_leaks():
    lines = leaks(6, lambda: run("1..4 | ForEach-Object { Site open.test | Out-Null }", quiet=True))
    check(f"nothing leaks past the VPN ({len(lines)} packets)", not lines)
    for line in lines[:4]:
        print(f"        {line}")


def check_aside(options):
    """The kill switch was there before Doorman, and lets nothing go to it."""
    time_needed = until_sites_answer(25, "only-vpn.test")
    check_vpn(f"Doorman gets installed while the VPN is on: it steps aside, sites answer through the VPN after {time_needed} ms",
              time_needed.isdigit())
    check("it says why", says("Start-Sleep 2; Get-Content $log", "shuts Doorman out"))
    check("the blocked app gets nowhere", not answers("open.test", BLOCKED_APP))
    check("an app that Windows' own firewall blocks doesn't either", not answers("open.test", APP_OF_FIREWALL))
    check_no_leaks()
    run(doorman(f"{options} --strict"))
    check("in strict mode, nothing gets out", not answers("open.test") and not answers("only-vpn.test"))
    run("Uninstall")
    check("without Doorman, the app that it has blocked works", answers("open.test", BLOCKED_APP))
    run(doorman(options))


def check_other_place(when):
    """A laptop gets to another network while the VPN is on, and back."""
    time_needed = move(3, "only-vpn.test")
    check_vpn(f"{when}: sites answer through the VPN after {time_needed} ms", time_needed.isdigit())
    move(2, "only-vpn.test")
    machine.cable(1, True)
    time.sleep(3)


def test_vpn():
    subprocess.run([f"{HERE}/vpn.sh", work], check=True)
    run(r"""
    foreach ($file in 'full.conf', 'halves.conf', 'company.conf', 'open.ovpn', 'strict.ovpn', 'ike-ca.crt', 'ike-user.pfx') { curl.exe --silent --fail --output "C:\trial\$file" "http://192.168.100.1:8000/$file" }
    Uninstall
    if (-not (Test-Path 'C:\Program Files\WireGuard')) { Start-Process msiexec '/i C:\trial\wireguard.msi /qn DO_NOT_LAUNCH=1' -Wait }
    if (-not (Test-Path 'C:\Program Files\OpenVPN')) { Start-Process msiexec '/i C:\trial\openvpn.msi /qn' -Wait }
    Test-Path 'C:\Program Files\WireGuard\wireguard.exe', 'C:\Program Files\OpenVPN\bin\openvpn.exe'
    certutil.exe -addstore -f Root C:\trial\ike-ca.crt | Out-Null
    powershell.exe -NoProfile -Command {
        Import-PfxCertificate C:\trial\ike-user.pfx Cert:\LocalMachine\My -Password (ConvertTo-SecureString trial -AsPlainText -Force) | Out-Null
        Remove-VpnConnection -AllUserConnection -Name Company -Force -ErrorAction SilentlyContinue
        Add-VpnConnection -AllUserConnection -Name Company -ServerAddress vpn.test -TunnelType Ikev2 -AuthenticationMethod MachineCertificate -EncryptionLevel Required -Force
        Set-VpnConnection -AllUserConnection -Name Company -MachineCertificateIssuerFilter C:\trial\ike-ca.crt
        Set-VpnConnectionIPsecConfiguration -AllUserConnection -ConnectionName Company -EncryptionMethod AES256 -IntegrityCheckMethod SHA256 -DHGroup Group14 -CipherTransformConstants AES256 -AuthenticationTransformConstants SHA256128 -PfsGroup None -Force
    }
    """, 400)
    lines = leaks(8, lambda: run("1..4 | ForEach-Object { Site open.test | Out-Null }", quiet=True))
    check(f"without a VPN, the test sees what goes over the cable ({len(lines)} packets)", len(lines) > 8)
    check("the site for VPNs doesn't answer without one", not answers("only-vpn.test"))
    # Unlike others, it makes no route to its server. Its driver sends in the name of this program.
    knows_wireguard = r'--vpn "C:\Program Files\WireGuard\wireguard.exe"'
    vpns = [
        ("WireGuard with its kill switch", wireguard("full"), knows_wireguard),
        ("WireGuard without a kill switch", wireguard("halves"), knows_wireguard),
        ("OpenVPN", openvpn("open"), ""),
        ("OpenVPN that blocks other DNS servers", openvpn("strict"), ""),
        ("IKEv2, which Windows has built in", IKEV2, ""),
    ]
    for name, (up, down), options in vpns:
        title(name)
        time_needed = until_sites_answer(25, "only-vpn.test", after=up)
        check_vpn(f"without Doorman, the VPN connects: sites answer through the VPN after {time_needed} ms", time_needed.isdigit())
        is_first = name == "WireGuard with its kill switch"
        if is_first:
            check_other_place("without Doorman, at another place")
        run(doorman(options))
        if is_first:
            check_aside(options)
        else:
            check_through_vpn("Doorman gets installed while the VPN is on")
        run(down)
        time_needed = until_sites_answer(30)
        check_vpn(f"the VPN ends: sites answer after {time_needed} ms", time_needed.isdigit())
        check("the blocked site doesn't", not answers("blocked.test"))
        run("Restart-Service DoormanTrial; Start-Sleep 2")  # so that it doesn't know the server of the VPN yet
        check_through_vpn("the VPN connects while Doorman is on", after=up)
        run("Restart-Service DoormanTrial")
        check_through_vpn("Doorman starts again while the VPN is on")
        if is_first:
            run(down + "; Restart-Service DoormanTrial; Start-Sleep 2")
            check_through_vpn("the VPN connects to a server that Doorman knows", after=up)
            check_other_place("at another place")
            check("the blocked site doesn't", not answers("blocked.test"))
        run(down + "; Uninstall")

    title("WireGuard, only for the network of a company")
    up, down = wireguard("company")
    print(f"        without Doorman, a server of the company answers after {until_sites_answer(20, 'office.test', after=up)} ms")
    run(down)
    run(doorman(f"{knows_wireguard} --block-site secret.office.test"))
    time_needed = until_sites_answer(20, "office.test", after=up)
    check_vpn(f"the VPN connects while Doorman is on: a server of the company answers after {time_needed} ms", time_needed.isdigit())
    check("another site answers", answers("open.test"))
    check("a blocked one of the company doesn't", not answers("secret.office.test"))
    run(down + "; Uninstall")


# Its service always runs, and gives its filters the first place in Windows. The commands ask it, with a time limit.
MULLVAD = r"""
$mullvad = 'C:\Program Files\Mullvad VPN\resources\mullvad.exe'
function Vpn([string]$words) {
    $files = @{ RedirectStandardInput = 'C:\trial\key.txt'; RedirectStandardOutput = 'C:\trial\vpn.txt'; RedirectStandardError = 'C:\trial\vpn-errors.txt' }
    $command = Start-Process $mullvad $words -NoNewWindow -PassThru @files
    if (-not $command.WaitForExit(15000)) { $command.Kill(); "${words}: no answer" }
    Get-Content C:\trial\vpn.txt, C:\trial\vpn-errors.txt
}
"""
# The groups of Windows' filter, by weight.
GROUPS = r"""
Remove-Item C:\trial\wfp.xml -ErrorAction SilentlyContinue
netsh.exe wfp show state file=C:\trial\wfp.xml | Out-Null
$groups = [regex]::Matches((Get-Content C:\trial\wfp.xml -Raw), '(?s)<subLayerKey>[^<]*</subLayerKey>\s*<displayData>\s*<name>([^<]*)</name>.*?<weight>(\d+)</weight>')
$groups | Sort-Object { [int]$_.Groups[2].Value } -Descending | Select-Object -First 4 | ForEach-Object { '{0:x4} {1}' -f [int]$_.Groups[2].Value, $_.Groups[1].Value }
"""


def test_vpn_app():
    """The app of a commercial VPN. An account would cost money, but it also takes my own server."""
    subprocess.run([f"{HERE}/vpn.sh", work], check=True)
    key, server = ((machine.work / name).read_text().strip() for name in ("user.key", "server.pub"))
    up, down = MULLVAD + "Vpn connect", MULLVAD + "Vpn disconnect; Start-Sleep 2"
    options = r'--vpn "C:\Program Files\Mullvad VPN\resources\mullvad-daemon.exe"'

    title("Mullvad, which was there before Doorman")
    run("Uninstall")
    run(MULLVAD + f"""
    Set-Content C:\\trial\\key.txt '{key}'
    if (-not (Test-Path $mullvad)) {{
        curl.exe --silent --fail --output C:\\trial\\mullvad.exe http://192.168.100.1:8000/mullvad.exe
        $installer = Start-Process C:\\trial\\mullvad.exe /S -PassThru
        "the installer has ended: $($installer.WaitForExit(240000))"
    }}
    Restart-Service MullvadVPN
    Start-Sleep 5
    Vpn 'lockdown-mode set off'
    Vpn 'relay set custom --v4-gateway 10.9.0.1 203.0.113.11 51820 {server} 10.9.0.2'
    """, 330)
    kill_switch_on = MULLVAD + "Vpn 'lockdown-mode set on'; Vpn disconnect; Start-Sleep 2"
    kill_switch_off = MULLVAD + "Vpn 'lockdown-mode set off'"
    run(kill_switch_on)
    check("without Doorman, its kill switch works", not answers("open.test"))
    time_needed = until_sites_answer(30, after=kill_switch_off)
    check(f"it is off: sites answer after {time_needed} ms", time_needed.isdigit())
    time_needed = until_sites_answer(30, "only-vpn.test", after=up)
    check(f"without Doorman, the VPN connects: sites answer through the VPN after {time_needed} ms", time_needed.isdigit())
    check_other_place("without Doorman, at another place")
    run(doorman(options))
    run(GROUPS)
    check_aside(options)
    run(down)
    time_needed = until_sites_answer(30)
    check_vpn(f"the VPN ends: sites answer after {time_needed} ms", time_needed.isdigit())
    check("the blocked site doesn't", not answers("blocked.test"))
    time_needed = until_sites_answer(30, "only-vpn.test", after=up)
    check_vpn(f"the VPN connects again: sites answer through it after {time_needed} ms", time_needed.isdigit())
    check("the blocked app gets nowhere", not answers("open.test", BLOCKED_APP))

    title("The same after a restart of Windows")
    run(down + "; shutdown.exe /r /t 3")
    machine.wait_until_ready(600)
    time.sleep(10)
    groups = run(GROUPS)
    check("Doorman's filters come first", "ffff Doorman" in groups)
    check_through_vpn("the VPN connects", after=up)
    # Only while the kill switch is on, Doorman has to overrule what comes after it.
    print(f"        an app that Windows' own firewall blocks gets through Doorman: {answers('only-vpn.test', APP_OF_FIREWALL)}")
    run("Restart-Service DoormanTrial")
    check_through_vpn("Doorman starts again while the VPN is on")
    check_other_place("at another place")
    check("the blocked site doesn't", not answers("blocked.test"))
    run(kill_switch_on)
    check("the kill switch is on without the VPN: nothing gets out", not answers("open.test"))
    check_no_leaks()
    time_needed = until_sites_answer(30, after=kill_switch_off)
    check_vpn(f"the kill switch is off: sites answer after {time_needed} ms", time_needed.isdigit())
    check("the blocked site doesn't", not answers("blocked.test"))
    time.sleep(3)
    check("an app that Windows' own firewall blocks gets nowhere", not answers("open.test", APP_OF_FIREWALL))
    run("Uninstall")
    time_needed = until_sites_answer(30, "only-vpn.test", after=up)
    check(f"without Doorman, the VPN works as before, after {time_needed} ms", time_needed.isdigit())
    run(down)


def answers(name, app="curl.exe"):
    """Whether a site answers this app, over whichever way there is."""
    return f"This is {name}." in run(f"Site {name} -app {app}", quiet=True)


if machine.is_running():
    clean_up()
else:
    set_up()
{"networks": test_networks, "power": test_power, "vpn": test_vpn, "integrity": test_integrity, "vpn-app": test_vpn_app, "commercial": lambda: (test_vpn_app(), test_vpn())}[part]()
print(f"\n{len(failed)} failed")
for what in failed:
    print(f"        {what}")
sys.exit(bool(failed))
