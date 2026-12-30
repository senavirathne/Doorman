import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
SHARE = r"""
$sharing = New-Object -ComObject HNetCfg.HNetShare
foreach ($side in @{ name = 'Ethernet'; kind = 0 }, @{ name = 'Wi-Fi'; kind = 1 }) {
    $connection = $sharing.EnumEveryConnection | Where-Object { $sharing.NetConnectionProps.Invoke($_).Name -eq $side.name }
    $sharing.INetSharingConfigurationForINetConnection.Invoke($connection).HOW
}
Start-Sleep 5
"""


def phone_gets(name="open.test"):
    load = ["curl", "--silent", "--max-time", "5", "--header", f"Host: {name}", "http://203.0.113.10/"]
    return __import__("subprocess").run(["sudo", "ip", "netns", "exec", "phone", *load], capture_output=True, text=True).stdout == f"This is {name}."


def pc_gets(name="open.test"):
    return f"This is {name}." in t.run(f"curl.exe --silent --max-time 5 http://{name}/", 30, quiet=True)


def tell(when):
    print(f"{when}: the PC {'gets the site' if pc_gets() else 'gets nothing'}, the phone {'gets it' if phone_gets() else 'gets nothing'}", flush=True)


t.run(SHARE.replace("HOW", "EnableSharing($side.kind)"), 60, quiet=True)
shell("sudo", "bash", "-euc", """
    kill "$(cat /run/router-2.pid)"
    ip netns add phone
    ip link set tap2 netns phone
    ip -n phone address add 192.168.137.50/24 dev tap2
    ip -n phone link set tap2 up
    ip -n phone route add default via 192.168.137.1
""")
time.sleep(5)
tell("shared, with Doorman")
t.run(f"{tools.DOORMAN} status | Select-Object -First 3", 30)
t.run(f"{tools.DOORMAN} strict on; Start-Sleep 5; {tools.DOORMAN} status | Select-Object -First 3", 30)
tell("in strict mode")
t.run("Get-NetRoute -InterfaceIndex 1 | Format-Table DestinationPrefix, NextHop, RouteMetric", 30)
t.run("Stop-Process -Name doorman -Force; Start-Sleep 2", 30)
tell("after a crash in strict mode")
t.run(SHARE.replace("HOW", "DisableSharing()"), 60, quiet=True)
tell("and without sharing")
t.run(f"{tools.DOORMAN} strict off", 30)
tell("after `doorman strict off` without the firewall")
t.run("Get-NetRoute -InterfaceIndex 1 | Format-Table DestinationPrefix, NextHop, RouteMetric", 30)
t.run("Start-Service Doorman; Start-Sleep 4", 30)
tell("with Doorman again")
shell("sudo", "bash", "-euc", "ip -n phone link set tap2 netns 1; ip netns delete phone")
shell("trial/vm/place.sh", "2", "2")
time.sleep(5)
print("THE END")
