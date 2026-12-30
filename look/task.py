import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
lab.run("""
$program = 'C:\\Program Files\\Doorman\\doorman-approval.exe'
foreach ($i in 1..3) { "the dialog's program needs $([int](Measure-Command { cmd /c "`"$program`" nothing 2>nul" }).TotalMilliseconds) ms" }
""", 100)
t.run_with_log()

for name in "first", "second":
    print(f"\n==== the {name} change")
    t.as_person("block C:\\Windows\\System32\\ping.exe")
    t.follow(name, 30 if name == "first" else 8)
    lab.key("esc")
    time.sleep(3)
    t.says()
lab.run("Get-Content C:\\trial\\doorman.txt -Tail 60", 30)
print("THE END")
