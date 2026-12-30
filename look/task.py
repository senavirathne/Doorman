import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
lab.key("esc")  # Windows' own question from the last task
time.sleep(2)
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
lab.run("Get-Process doorman | Where-Object SessionId -gt 0 | Stop-Process -Force; Start-Sleep 3; Get-Process | Where-Object SessionId -gt 0 | Where-Object Name -match 'doorman|Cred' | Format-Table Name, Id; (Get-Service Doorman).Status", 60)
t.picture("leaves")

print("\n==== a question about an app")
lab.run("& 'C:\\Program Files\\Doorman\\doorman.exe' add-profile Asks ask; & 'C:\\Program Files\\Doorman\\doorman.exe' use Asks; & 'C:\\Program Files\\Doorman\\doorman.exe' status", 60)
lab.as_user("cmd.exe", '/c "curl.exe --silent --show-error http://open.test/ > C:\\Users\\Public\\out.txt 2>&1 & echo ended >> C:\\Users\\Public\\out.txt"')
time.sleep(5)
t.picture("alert")
print("THE END")
