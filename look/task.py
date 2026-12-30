import importlib
import sys

import tools

importlib.reload(tools)
sys.path.insert(0, "trial/vm")
import checks
import interface

importlib.reload(checks)
importlib.reload(interface)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.run(f"""
foreach ($app in '{interface.CHAT}', '{interface.GAME}') {{ New-Item (Split-Path $app) -ItemType Directory -Force | Out-Null; Copy-Item C:\\Windows\\System32\\curl.exe $app -Force }}
Remove-Item C:\\Users\\tester\\AppData\\Local\\Doorman -Recurse -Force -ErrorAction SilentlyContinue
Get-ChildItem 'Registry::HKEY_USERS\\*\\Control Panel\\NotifyIconSettings\\*' -ErrorAction SilentlyContinue |
    Where-Object {{ $_.GetValue('ExecutablePath') -match 'doorman' }} | ForEach-Object {{ Remove-ItemProperty $_.PSPath IsPromoted -ErrorAction SilentlyContinue }}
""", 60, quiet=True)
t.open_eyes()
interface.try_all(t, (interface.try_ai, interface.try_files))
print(f"\n{len(checks.failed)} failed: {checks.failed}")

CHAT = interface.CHAT


def scale(percent):
    """As in the settings of the screen. It counts after the next start of Windows."""
    t.run(f"""
    Get-ChildItem Registry::HKEY_USERS | Where-Object Name -match 'S-1-5-21-[0-9-]+$' | ForEach-Object {{
        $desktop = "$($_.PSPath)\\Control Panel\\Desktop"
        Set-ItemProperty $desktop LogPixels {percent * 96 // 100} -Type DWord
        Set-ItemProperty $desktop Win8DpiScaling {int(percent != 100)} -Type DWord
    }}
    """, 30)
    t.restart()
    t.open_eyes()


def walk(name):
    t.as_user("conhost.exe", f'--headless "{CHAT}" --silent --max-time 5 --output NUL http://open.test/')
    t.as_user(f"{tools.HOME}\\doorman-menu.exe")
    print("the window is there:", t.sees("Settings", 20))
    time.sleep(2)
    t.look()
    window = next(thing for thing in t.look() if thing.window == t.WINDOW and thing.kind == "Pane")
    print("the page:", window)
    t.picture(f"{name}-window")
    t.click_on("Advanced", window=t.WINDOW)
    time.sleep(2)
    t.click_on("Connections", window=t.WINDOW)
    time.sleep(2)
    t.picture(f"{name}-connections")
    t.click_on("Simple", window=t.WINDOW)
    time.sleep(2)
    t.show_icon()
    t.click_on("Doorman", window=t.TASKBAR)
    time.sleep(3)
    things = [thing for thing in t.look() if thing.window == t.MENU]
    print("the menu:", things[0] if things else None, "with its pin:", any(thing.name == "Pin" for thing in things))
    t.picture(f"{name}-menu")
    t.click_on("chat", window=t.MENU)
    time.sleep(3)
    t.picture(f"{name}-approval")
    t.key("esc")
    time.sleep(1)
    t.key("esc")


for percent in 150, 200:
    print(f"\n==== {percent} %", flush=True)
    try:
        scale(percent)
        walk(str(percent))
    except Exception as error:
        print(f"FAILED: {error!r}")
        t.look()
        t.describe()
        t.picture(f"failed-{percent}")
scale(100)
print("THE END")
