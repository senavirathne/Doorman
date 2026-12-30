import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()


def tell_errors():
    """The copy that gets built here says what goes wrong."""
    path = Path("src/bin/doorman-menu/pc/frame.rs")
    text = path.read_text()
    old = "let _ = self.view().map(|view| view.set_theme(theme, is_dark));"
    assert text.count(old) == 1
    new = """let line = format!("theme {theme:?}, dark {is_dark}: {:?}\\n", self.view().map(|view| view.set_theme(theme, is_dark)));
        let file = std::fs::File::options().create(true).append(true).open("C:/Users/Public/menu.txt");
        let _ = file.and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));"""
    path.write_text(text.replace(old, new))


tell_errors()
t.build()
shell("git", "checkout", "-q", "src")
t.install()
t.open_eyes()
t.run("Remove-Item C:\\Users\\tester\\AppData\\Local\\Doorman -Recurse -Force -ErrorAction SilentlyContinue; Remove-Item C:\\Users\\Public\\menu.txt -ErrorAction SilentlyContinue", 30, quiet=True)


def start_menu(words=""):
    t.as_user(f"{tools.HOME}\\doorman-menu.exe", words)


def looks_dark(when):
    """The color of a place on the page without text."""
    ppm = t.work / "screen.ppm"
    t.qmp("screendump", filename=str(ppm))
    time.sleep(0.4)
    data = ppm.read_bytes()
    width, height = (int(number) for number in data.split(b"\n", 2)[1].split())
    dot = lambda x, y: tuple(data[len(data) - 3 * width * height + 3 * (y * width + x):][:3])
    print(f"{when}: the page is {dot(900, 690)}, and the bar above it {dot(700, 64)}")


print("==== dark before the start")
t.as_person("set theme dark")
time.sleep(2)
t.says()
start_menu()
print("the window is there:", t.sees("Settings", 15))
time.sleep(1)
looks_dark("at the start")
t.picture("dark-from-the-start")
print("==== light, with a click")
t.click_on("Settings", window=t.WINDOW)
t.click_on("Light", window=t.WINDOW)
time.sleep(2)
looks_dark("light")
print("==== dark, with a click")
t.click_on("Dark", window=t.WINDOW)
time.sleep(1)
looks_dark("dark, after 1 s")
time.sleep(3)
looks_dark("dark, after 4 s")
t.picture("dark")
t.click_on("Done", window=t.WINDOW)
time.sleep(1)
looks_dark("another page")
t.run("Get-Content C:\\Users\\Public\\menu.txt; Get-Process doorman-menu, msedgewebview2 -ErrorAction SilentlyContinue | Format-Table Name, Id", 30)


print("######## the walk")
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


def start_menu(words=""):
    t.as_user(f"{tools.HOME}\\doorman-menu.exe", words)


def icon():
    t.run("""
    Get-ChildItem 'Registry::HKEY_USERS\\*\\Control Panel\\NotifyIconSettings\\*' -ErrorAction SilentlyContinue |
        Where-Object { $_.GetValue('ExecutablePath') -match 'doorman' } | ForEach-Object { Remove-ItemProperty $_.PSPath IsPromoted -ErrorAction SilentlyContinue }
    """, 30)
    start_menu("at-sign-in")
    time.sleep(5)
    t.click_on("Show Hidden Icons", window=t.TASKBAR)
    print("the door is in the small menu:", t.sees("Doorman", 5))
    t.describe()


def window():
    t.key("esc")
    start_menu()
    print("the window says that the door is hidden:", t.sees("Windows hides Doorman", 15))
    t.look()
    t.describe()


def taskbar_settings():
    t.click_on("Open the settings", window=t.WINDOW)
    time.sleep(6)


def menu():
    t.run("Stop-Process -Name SystemSettings -Force -ErrorAction SilentlyContinue", 30, quiet=True)
    t.show_icon()
    t.key("alt", "f4")
    time.sleep(1)
    print("the window has closed:", t.find("Settings", None, 1, t.WINDOW) is None)
    thing = t.find("Doorman", window=t.TASKBAR)
    print(thing)
    t.click(thing.x, thing.y)
    start = time.time()
    t.follow("menu-opens", 4)
    print("the menu shows the app:", bool(t.find("chat", None, 10, t.MENU)), f"{time.time() - start:.1f} s")
    t.describe()


def switch():
    t.click_on("chat", window=t.MENU)
    time.sleep(2)
    t.picture("switch-asks")
    t.type(tools.PASSWORD + "\n")
    time.sleep(4)
    t.run(f"{tools.DOORMAN} rules", 30)
    print("the app gets the site:", gets(CHAT), "and another one does:", gets("curl.exe"))
    t.look()
    t.describe()


def back():
    t.click_on("chat", window=t.MENU)
    time.sleep(2)
    t.type(tools.PASSWORD + "\n")
    time.sleep(4)
    print("the app gets the site again:", gets(CHAT))


def escape():
    t.key("esc")
    time.sleep(1)
    print("the menu is closed:", t.find("chat", None, 1, t.MENU) is None)


def again():
    t.click_on("Doorman", window=t.TASKBAR)
    start = time.time()
    t.follow("menu-opens-again", 3)
    print("the menu is there:", bool(t.find("chat", None, 5, t.MENU)))


def pinned():
    t.click_on("Pin", window=t.MENU)
    time.sleep(2)
    t.click(200, 400)  # elsewhere
    time.sleep(1)
    print("the pinned menu stays:", bool(t.find("chat", None, 3, t.MENU)))
    t.describe()


def privacy():
    start_menu()
    t.click_on("Advanced", window=t.WINDOW)
    t.click_on("Privacy", window=t.WINDOW)
    time.sleep(3)


def terminal():
    t.click_on("Terminal and AI", window=t.WINDOW)
    time.sleep(2)


def strict():
    t.click_on("Settings", window=t.WINDOW)
    t.click_on("Strict mode", window=t.WINDOW)
    time.sleep(2)
    t.picture("strict-asks")
    t.type(tools.PASSWORD + "\n")
    time.sleep(3)
    print("strict mode is on:", t.run("Test-Path C:\\ProgramData\\Doorman\\doorman.strict", 30))


connect("C:\\Windows\\System32\\curl.exe", "http://open.test/", "https://www.blocked.test/")
connect(CHAT, "http://open.test/big", "https://office.test/", "http://secret.office.test/")
for name, action in [("icon", icon), ("window", window), ("settings of the taskbar", taskbar_settings), ("menu", menu), ("switch", switch), ("back", back),
                     ("escape", escape), ("again", again), ("pinned", pinned), ("privacy", privacy), ("terminal", terminal), ("strict", strict)]:
    step(name, action)
t.run("Get-Process doorman*, msedgewebview2 -ErrorAction SilentlyContinue | Format-Table Name, Id, @{ n = 'MB'; e = { [int]($_.WorkingSet64 / 1MB) } }, @{ n = 'private'; e = { [int]($_.PrivateMemorySize64 / 1MB) } }, CPU", 30)
print("THE END")
