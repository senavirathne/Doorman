import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.open_eyes()

print("\n==== a change, first with a wrong password")
t.as_person("block C:\\Windows\\System32\\ping.exe")
t.follow("change", 5)
t.type("not-this-one\n")
t.follow("wrong", 4)
t.type(tools.PASSWORD + "\n")
time.sleep(4)
t.says()

print("\n==== cancelled")
t.as_person("block C:\\Windows\\System32\\notepad.exe")
time.sleep(3)
t.key("esc")
time.sleep(3)
t.says()
time.sleep(18)  # nobody may ask again so soon

print("\n==== many changes")
many = " ".join(f'"block C:\\Windows\\System32\\curl.exe {number}.example.com until 23:0{number % 10}"' for number in range(40))
t.as_person(f"do {many}")
t.follow("list", 4)
t.look(); t.describe()
t.type("\n")
t.follow("list-then", 4)
t.type(tools.PASSWORD + "\n")
time.sleep(4)
t.says()
t.run(f"({tools.DOORMAN} rules | Select-String example.com).Count", 30)

print("\n==== a program in the background asks, such as an AI, while someone types elsewhere")
t.as_user("notepad.exe")
time.sleep(4)
t.as_user("conhost.exe", f'--headless "{tools.HOME}\\doorman.exe" block C:\\Windows\\System32\\write.exe')
t.follow("background", 6)
t.look(); t.describe()
t.run("Stop-Process -Name Notepad, doorman -Force -ErrorAction SilentlyContinue; Start-Service Doorman", 30, quiet=True)
t.run(f"{tools.DOORMAN} rules | Select-String -NotMatch example.com", 30)
print("THE END")
