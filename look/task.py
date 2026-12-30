import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.open_eyes()
DOORMAN = "& 'C:\\Program Files\\Doorman\\doorman.exe'"
lab.run(f"""
{DOORMAN} block C:\\Windows\\System32\\curl.exe blocked.test
{DOORMAN} rules
""", 30)
for words in ("http://open.test/", "http://www.blocked.test/", "-k https://open.test/", "http://office.test/"):
    lab.as_user("conhost.exe", f"--headless curl.exe --silent --max-time 5 --output NUL {words}")

print("\n==== only the icon")
lab.as_user("C:\\Program Files\\Doorman\\doorman-menu.exe", "at-sign-in")
time.sleep(4)
t.tell()
t.show_icon()
t.picture("icon")
lab.run("Get-Process doorman*, msedgewebview2 -ErrorAction SilentlyContinue | Format-Table Name, Id, @{ n = 'MB'; e = { [int]($_.WorkingSet64 / 1MB) } }, @{ n = 'private'; e = { [int]($_.PrivateMemorySize64 / 1MB) } }, CPU", 30)

print("\n==== the menu")
start = time.time()
t.click_on("Doorman")
t.follow("menu", 8)
t.tell()

print("\n==== the window")
lab.as_user("C:\\Program Files\\Doorman\\doorman-menu.exe")
t.follow("window", 8)
t.tell()
lab.run("Get-Process doorman*, msedgewebview2 -ErrorAction SilentlyContinue | Format-Table Name, Id, @{ n = 'MB'; e = { [int]($_.WorkingSet64 / 1MB) } }, @{ n = 'private'; e = { [int]($_.PrivateMemorySize64 / 1MB) } }, CPU", 30)
print("THE END")
