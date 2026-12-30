import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
lab.key("esc")
t.build()
t.install()
lab.run("""
Stop-Service Doorman
$program = 'C:\\Program Files\\Doorman\\doorman-approval.exe'
foreach ($i in 1..3) { "the dialog's program needs $([int](Measure-Command { cmd /c "`"$program`" nothing 2>nul" }).TotalMilliseconds) ms" }
Start-Process 'C:\\Program Files\\Doorman\\doorman.exe' run -RedirectStandardOutput C:\\trial\\doorman.txt -RedirectStandardError C:\\trial\\doorman-error.txt
Start-Sleep 5
Get-MpComputerStatus -ErrorAction SilentlyContinue | Format-List RealTimeProtectionEnabled, AntivirusSignatureLastUpdated, IsTamperProtected
""", 60)

for name in "first", "second":
    print(f"\n==== the {name} change")
    t.as_person("block C:\\Windows\\System32\\ping.exe")
    t.follow(name, 30 if name == "first" else 8)
    lab.key("esc")
    time.sleep(3)
    t.says()
lab.run("Get-Content C:\\trial\\doorman.txt -Tail 60; Get-Content C:\\trial\\doorman-error.txt -Tail 20", 30)
print("THE END")
