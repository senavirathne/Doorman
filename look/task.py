import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
lab.run("Get-Service Doorman | Stop-Service; Remove-Item C:\\ProgramData\\Doorman -Recurse -Force -ErrorAction SilentlyContinue", 60, quiet=True)
t.build()
t.install()
lab.run("Get-ChildItem C:\\ProgramData\\Doorman -Recurse | Select-Object FullName, Length | Format-Table -AutoSize -Wrap", 30)

print("\n==== the first change")
t.as_person("block C:\\Windows\\System32\\ping.exe")
t.follow("first", 25)
lab.run("Get-Process doorman*, Cred* | Format-Table Name, Id, SessionId, StartTime, CPU", 30)
lab.key("esc")
time.sleep(3)
t.says()

print("\n==== and the second")
t.as_person("block C:\\Windows\\System32\\ping.exe")
t.follow("second", 12)
lab.run("Get-Process doorman*, Cred* | Format-Table Name, Id, SessionId, StartTime, CPU", 30)
lab.key("esc")
time.sleep(3)
t.says()
lab.run("Get-Content C:\\ProgramData\\Doorman\\records\\*.log -Tail 40", 30)
print("THE END")
