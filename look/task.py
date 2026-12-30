import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
shell("sudo", "rm", "-f", "/run/router-2.pid")
shell("trial/vm/place.sh", "2", "2")
time.sleep(5)
t.build()
t.install()
WAIT = r"""
$start = Get-Date
$answers = @{}
while (((Get-Date) - $start).TotalSeconds -lt 40 -and $answers.Count -lt 2) {
    foreach ($way in @{ name = 'by address'; words = 'http://203.0.113.10/' }, @{ name = 'by name'; words = 'http://open.test/' }) {
        if (-not $answers[$way.name] -and (curl.exe --silent --max-time 2 $way.words) -match 'This is') { $answers[$way.name] = 1; "$($way.name): after $([int]((Get-Date) - $start).TotalMilliseconds) ms" }
    }
    Start-Sleep -Milliseconds 100
}
"answers: $($answers.Keys -join ', ')"
"""
COUNT = r"""
netsh.exe wfp show filters file=C:\trial\filters.xml | Out-Null
"filters of Doorman: $((Select-String -SimpleMatch '<name>Doorman</name>' C:\trial\filters.xml).Count)"
"""
t.run(f"{tools.DOORMAN} strict on; Start-Sleep 4", 30)
t.run(WAIT, 60)
print("\n==== after a crash")
t.run("Stop-Process -Name doorman -Force; Start-Sleep 1", 30)
t.run(COUNT, 60)
t.run("curl.exe --silent --show-error --max-time 3 http://open.test/; curl.exe --silent --show-error --max-time 3 http://203.0.113.10/", 30)
print("\n==== strict off, without the firewall")
t.run(f"{tools.DOORMAN} strict off", 30)
t.run(WAIT, 60)
t.run(COUNT, 60)
print("\n==== strict on, a crash, and Doorman comes back")
t.run(f"Start-Service Doorman; Start-Sleep 3; {tools.DOORMAN} strict on; Start-Sleep 3; Stop-Process -Name doorman -Force; Start-Sleep 1; Start-Service Doorman", 60)
t.run(WAIT, 60)
print("\n==== strict off, while it runs")
t.run(f"{tools.DOORMAN} strict off; Start-Sleep 3; Stop-Process -Name doorman -Force", 30)
t.run(WAIT, 60)
t.run(COUNT, 60)
print("THE END")
