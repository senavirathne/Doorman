import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.open_eyes()
CHAT = "C:\\Program Files\\My Chat\\chat.exe"
t.run(f"""
New-Item 'C:\\Program Files\\My Chat' -ItemType Directory -Force | Out-Null
Copy-Item C:\\Windows\\System32\\curl.exe '{CHAT}' -Force
Remove-Item C:\\Users\\tester\\AppData\\Local\\Doorman -Recurse -Force -ErrorAction SilentlyContinue
""", 30, quiet=True)


def connect(program, *addresses):
    for address in addresses:
        t.as_user("conhost.exe", f'--headless "{program}" --silent --insecure --max-time 5 --output NUL {address}')


def gets(program, address="http://open.test/"):
    return "This is" in t.run(f"& '{program}' --silent --max-time 5 {address}", 30, quiet=True)


def step(name, action):
    """A failure is not the end of the walk."""
    print(f"\n==== {name}", flush=True)
    try:
        action()
    except Exception as error:
        print(f"FAILED: {error!r}", flush=True)
        t.look()
        t.describe()
    t.picture(name.replace(" ", "-"))


def icon():
    t.as_user(f"{tools.HOME}\\doorman-menu.exe", "at-sign-in")
    time.sleep(5)
    t.click_on("Show Hidden Icons")
    print("the door is in the small menu:", t.sees("Doorman", 5))
    t.describe()


def window():
    t.key("esc")
    t.as_user(f"{tools.HOME}\\doorman-menu.exe")
    print("the window says that the door is hidden:", t.sees("Windows hides Doorman", 15))
    t.describe()


def menu():
    t.show_icon()
    start = time.time()
    thing = t.click_on("Doorman", seconds=5)
    print(thing)
    print("the menu shows the app:", t.sees("chat", 10), f"{time.time() - start:.1f} s")
    t.describe()


def switch():
    t.click_on("chat")
    time.sleep(2)
    t.picture("switch-asks")
    t.type(tools.PASSWORD + "\n")
    time.sleep(3)
    t.run(f"{tools.DOORMAN} rules", 30)
    print("the app gets the site:", gets(CHAT), "and another one does:", gets("curl.exe"))
    t.look()
    t.describe()


def escape():
    t.key("esc")
    time.sleep(1)
    print("the menu is closed:", t.misses("Quit Doorman", 3))


def advanced():
    t.as_user(f"{tools.HOME}\\doorman-menu.exe")
    t.click_on("Advanced")
    time.sleep(2)
    t.look()
    t.describe()


def connections():
    t.click_on("Connections")
    time.sleep(3)
    t.look()
    t.describe()


def settings():
    t.click_on("Settings")
    time.sleep(2)
    t.look()
    t.describe()


def dark():
    t.click_on("Dark")
    time.sleep(2)


connect("C:\\Windows\\System32\\curl.exe", "http://open.test/", "https://www.blocked.test/")
connect(CHAT, "http://open.test/big", "https://office.test/", "http://secret.office.test/")
step("icon", icon)
step("window", window)
step("menu", menu)
step("switch", switch)
step("escape", escape)
step("advanced", advanced)
step("connections", connections)
step("settings", settings)
step("dark", dark)
t.run("Get-Process doorman*, msedgewebview2 -ErrorAction SilentlyContinue | Format-Table Name, Id, @{ n = 'MB'; e = { [int]($_.WorkingSet64 / 1MB) } }, @{ n = 'private'; e = { [int]($_.PrivateMemorySize64 / 1MB) } }, CPU", 30)
print("THE END")
