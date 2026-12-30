import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()

print("\n==== reads without rights")
t.as_person("data")
t.says()

print("\n==== a change")
t.as_person("block C:\\Windows\\System32\\ping.exe")
t.picture("change")
lab.type("not-this-one\n")
time.sleep(4)
t.picture("change-wrong")
lab.type("Only-For-Tests-1\n")
time.sleep(4)
t.says()
lab.run("& 'C:\\Program Files\\Doorman\\doorman.exe' rules", 30)

print("\n==== cancelled")
t.as_person("block C:\\Windows\\System32\\notepad.exe")
lab.key("esc")
time.sleep(3)
t.says()

print("\n==== many changes")
many = " ".join(f'"block C:\\Windows\\System32\\curl.exe {number}.example.com until 18:0{number % 10}"' for number in range(40))
t.as_person(f"do {many}")
t.picture("list")
lab.type("\n")
time.sleep(4)
t.picture("list-then")
lab.key("esc")
time.sleep(2)
t.says()

print("\n==== the program that asks goes away")
t.as_person("block C:\\Windows\\System32\\notepad.exe")
lab.run("Stop-Process -Name doorman -Force -ErrorAction SilentlyContinue; Start-Sleep 3; Get-Process | Where-Object SessionId -gt 0 | Where-Object Name -match 'doorman|Cred' | Format-Table Name, Id; Get-Service Doorman | Format-Table Status", 60)
t.picture("leaves")

print("\n==== the window and the icon")
lab.as_user("C:\\Program Files\\Doorman\\doorman-menu.exe")
time.sleep(12)
t.picture("window")
lab.run("""
Get-Process | Where-Object Name -match 'doorman|msedgewebview2' | Format-Table Name, Id, SessionId, @{ n = 'MB'; e = { [int]($_.WorkingSet64 / 1MB) } }, @{ n = 'private'; e = { [int]($_.PrivateMemorySize64 / 1MB) } }, CPU
""", 60)
t.show_icon()
t.picture("icon")
print("THE END")
# 2
