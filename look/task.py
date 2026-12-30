import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
for cable in 1, 2:
    shell("trial/vm/place.sh", str(cable), str(cable))
time.sleep(10)
lab.run("""
foreach ($name in 'open.test', 'wdcp.microsoft.com') {
    $result = 'nothing'
    $time = Measure-Command { try { $result = (Resolve-DnsName $name -ErrorAction Stop).IPAddress -join ', ' } catch { $script:result = $_.Exception.Message } }
    "$name`: $result, $([int]$time.TotalMilliseconds) ms"
}
""", 60)
t.build()
t.install()

print("\n==== a change")
t.as_person("block C:\\Windows\\System32\\ping.exe")
t.follow("change", 6)
lab.type("not-this-one\n")
t.follow("wrong", 4)
lab.type("Only-For-Tests-1\n")
time.sleep(4)
t.says()
lab.run("& 'C:\\Program Files\\Doorman\\doorman.exe' rules", 30)

print("\n==== cancelled")
t.as_person("block C:\\Windows\\System32\\notepad.exe")
time.sleep(1)
lab.key("esc")
time.sleep(3)
t.says()
time.sleep(18)  # nobody may ask again so soon

print("\n==== many changes")
many = " ".join(f'"block C:\\Windows\\System32\\curl.exe {number}.example.com until 23:0{number % 10}"' for number in range(40))
t.as_person(f"do {many}")
t.follow("list", 3)
lab.type("\n")
t.follow("list-then", 4)
lab.type("Only-For-Tests-1\n")
time.sleep(4)
t.says()
lab.run("(& 'C:\\Program Files\\Doorman\\doorman.exe' rules | Select-String example.com).Count", 30)

print("\n==== the program that asks goes away")
t.as_person("block C:\\Windows\\System32\\notepad.exe")
time.sleep(1)
t.picture("before")
lab.run("Get-Process doorman | Where-Object SessionId -gt 0 | Stop-Process -Force; Start-Sleep 3; Get-Process | Where-Object SessionId -gt 0 | Where-Object Name -match 'doorman|Cred' | Format-Table Name, Id; (Get-Service Doorman).Status", 60)
t.picture("leaves")
print("THE END")
