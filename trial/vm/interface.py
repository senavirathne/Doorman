#!/usr/bin/env python3
"""interface.py <folder>: tries Doorman on a desktop Windows 11 as a person does, with the mouse, the keyboard and a password. The
folder also has the files for Windows: Doorman's programs, `WebView2Loader.dll` and `wintun.dll`."""

import sys
import time

from checks import check, failed, finish, title
from person import HIDDEN_ICONS, MENU, QUESTION, SIGN_IN, TASKBAR, WINDOW, Person

FILES_DIALOG = QUESTION  # Windows gives all dialogs the same class

HOME = r"C:\Program Files\Doorman"
DOORMAN = rf"& '{HOME}\doorman.exe'"
FILES = "doorman.exe", "doorman-approval.exe", "doorman-menu.exe", "WebView2Loader.dll", "wintun.dll"
PASSWORD = "Only-For-Tests-1"  # as in autounattend.xml
# Copies of curl.exe stand for apps that people have installed.
CHAT, GAME = r"C:\Program Files\My Chat\chat.exe", r"C:\Program Files\My Game\game.exe"
# What Windows itself needs may always connect. Otherwise it would ask too.
ASK = rf"{DOORMAN} kind Default ask; {DOORMAN} allow C:\Windows\System32\svchost.exe"


def install(person):
    """As the installer will do it: the firewall is a service, and all programs are where only administrators can change them."""
    person.run(f"""
    foreach ($folder in '{HOME}', 'C:\\ProgramData\\Doorman') {{ New-Item $folder -ItemType Directory -Force | Out-Null }}
    foreach ($app in '{CHAT}', '{GAME}') {{
        New-Item (Split-Path $app) -ItemType Directory -Force | Out-Null
        Copy-Item C:\\Windows\\System32\\curl.exe $app -Force
    }}
    Set-Content C:\\ProgramData\\Doorman\\doorman.rules 'allow * *' -Encoding ascii
    """, 60, quiet=True)
    for name in FILES:
        person.give(person.work / "files" / name, HOME)
    person.run(f"""
    New-Service Doorman -BinaryPathName '"{HOME}\\doorman.exe" run' -StartupType Automatic -DependsOn BFE | Out-Null
    Start-Service Doorman
    """, 60)
    person.open_eyes()


def service(person):
    return person.run("(Get-Service Doorman).Status", 30, quiet=True)


def has_rule(person, rule):
    return rule in person.run(f"{DOORMAN} rules", 30, quiet=True).splitlines()


def gets(person, app, site="open.test"):
    """Whether the app gets the site, when nobody has to answer anything."""
    return f"This is {site}." in person.run(f"& '{app}' --silent --max-time 5 http://{site}/", 30, quiet=True)


def start(person, app, address="http://open.test/"):
    """The app connects while the person looks at the screen. What it gets is in a file."""
    line = f'"{app}" --silent --show-error --max-time 60 {address} > C:\\Users\\Public\\app.txt 2>&1'
    person.run(f"""
    Remove-Item C:\\Users\\Public\\app.txt -ErrorAction SilentlyContinue
    Set-Content C:\\Users\\Public\\app.cmd '@{line}'
    """, 30, quiet=True)
    person.as_user("conhost.exe", r"--headless cmd.exe /c C:\Users\Public\app.cmd")


def got(person, text, seconds=10):
    """Whether the app that has started gets this."""
    said = person.run(f"""
    foreach ($i in 1..{seconds * 5}) {{
        $said = Get-Content C:\\Users\\Public\\app.txt -Raw -ErrorAction SilentlyContinue
        if ("$said".Contains('{text}')) {{ break }}
        Start-Sleep -Milliseconds 200
    }}
    $said""", seconds + 20, quiet=True)
    if text not in said:
        print(f"        the app has got: {said[-300:]!r}")
    return text in said


def start_menu(person, words=""):
    person.as_user(rf"{HOME}\doorman-menu.exe", words)


def show_icon(person):
    """What a person does in the settings of the taskbar."""
    person.run(r"""
    Get-ChildItem 'Registry::HKEY_USERS\*\Control Panel\NotifyIconSettings\*' -ErrorAction SilentlyContinue |
        Where-Object { $_.GetValue('ExecutablePath') -match 'doorman' } | ForEach-Object { Set-ItemProperty $_.PSPath IsPromoted 1 }
    """, 60, quiet=True)
    time.sleep(2)


def command(person, words):
    """In a terminal of the person, without the rights of an administrator."""
    person.as_user("cmd.exe", f'/c ""{HOME}\\doorman.exe" {words}"')


def scroll_to(person, name):
    """Turns the wheel over the page in the window until the person sees this."""
    page = next(thing for thing in person.look() if thing.window == WINDOW)
    person.point(page.x + page.width // 4, page.y)
    for _ in range(30):
        if person.find(name, seconds=0, window=WINDOW):
            person.scroll(1)  # it can have been at the edge
            return
        person.scroll(3)
        time.sleep(0.3)


def is_asked(person, seconds=10):
    """Whether Windows' own dialog to sign in is there."""
    return person.find("", {"Dialog"}, seconds, SIGN_IN) is not None


def sign_in(person, password=PASSWORD):
    if not is_asked(person):
        raise AssertionError("nobody asks for an approval")
    time.sleep(1)  # until its field has the keyboard
    person.type(password + "\n")


def try_icon(person):
    title("The icon beside the clock")
    start_menu(person, "at-sign-in")
    time.sleep(5)
    things = person.look()
    check("only the icon comes when someone signs in to Windows", not any(thing.window in (WINDOW, MENU) for thing in things))
    person.click_on("Show Hidden Icons", window=TASKBAR)
    check("the door is among the hidden icons, where Windows puts each new one", person.find("Doorman", window=HIDDEN_ICONS))
    person.key("esc")


def try_window(person):
    title("The window")
    start_menu(person)
    check("it opens", person.find("Settings", window=WINDOW))
    check("it says that Windows hides the door", person.sees("Windows hides Doorman", 5))
    person.click_on("Open the settings", window=WINDOW)
    time.sleep(5)
    check("the link opens the settings of Windows",
          "True" in person.run("[bool](Get-Process SystemSettings -ErrorAction SilentlyContinue); Stop-Process -Name SystemSettings -Force", 30, quiet=True))
    person.click_on("Leave it there", window=WINDOW)
    check("the note goes away", person.misses("Windows hides Doorman", 5))
    person.picture("window")


def try_menu(person):
    title("The menu at the icon")
    show_icon(person)
    begin = time.time()
    person.click_on("Doorman", window=TASKBAR)
    check("it opens", person.find("Pin", window=MENU))
    print(f"        after less than {time.time() - begin:.1f} s")
    person.key("esc")
    check("Escape closes it", not any(thing.window == MENU for thing in person.look()))
    person.click_on("Doorman", window=TASKBAR)
    person.click_on("chat", window=MENU)
    check("the switch of an app asks for an approval", is_asked(person))
    person.key("esc")
    time.sleep(2)
    check("Escape there changes nothing", not has_rule(person, f"block {CHAT} *") and gets(person, CHAT))
    person.click_on("chat", window=MENU)
    sign_in(person, "not this one")
    time.sleep(2)
    check("nor does a wrong password, and the question comes again", is_asked(person) and not has_rule(person, f"block {CHAT} *"))
    sign_in(person)
    check("with the right one, the menu says that the app is blocked", person.find("chat is blocked now.", None, 10, MENU))
    check("the app gets nowhere, and others go on", not gets(person, CHAT) and gets(person, GAME))
    person.picture("menu")
    person.click_on("chat", window=MENU)
    sign_in(person)
    check("the switch lets it connect again", person.find("chat is allowed now.", None, 10, MENU) and gets(person, CHAT))
    person.click_on("Pin", window=MENU)
    time.sleep(1)
    person.click(100, 400)  # elsewhere
    time.sleep(1)
    check("a pinned menu stays open", person.find("chat", None, 3, MENU))
    person.click_on("Pin", window=MENU)
    check("and closes without the pin", person.find("chat", None, 1, MENU) is None)


def try_question(person):
    title("A question about a new app")
    person.run(ASK, 30, quiet=True)
    start(person, CHAT)
    question = person.find("", {"Dialog"}, 10, QUESTION)
    check("it comes", question)
    person.picture("question")
    person.click_on("Allow", window=QUESTION)
    sign_in(person)
    check("Allow needs an approval, and then the app gets its page", got(person, "This is open.test."))
    check("the rule is there", has_rule(person, f"allow {CHAT} open.test"))
    start(person, GAME)
    question = person.find("", {"Dialog"}, 10, QUESTION)
    person.click(question.x, question.y - question.height // 2 + 15)  # its title
    person.key("ret")
    sign_in(person)
    check("the Return key blocks", got(person, "curl: ") and has_rule(person, f"block {GAME} open.test"))
    person.run(f"{DOORMAN} kind Default block-list; {DOORMAN} remove '{CHAT}' open.test; {DOORMAN} remove '{GAME}' open.test", 30, quiet=True)


def try_limit(person):
    title("A data limit")
    person.run(f"{DOORMAN} limit Default 50 MB a day", 30, quiet=True)
    start(person, CHAT, "http://open.test/big")
    check("a notice comes when it is reached", person.find("", {"Dialog"}, 20, QUESTION))
    person.picture("limit")
    check("then no app gets anything", not gets(person, GAME))
    person.run(f"{DOORMAN} limit Default none; Start-Sleep 2", 30, quiet=True)
    check("without the limit, the notice goes away and apps go on",
          not any(thing.window == QUESTION for thing in person.look()) and gets(person, GAME))


def try_ai(person):
    title("What an AI may change")
    command(person, f'add-ai-app "{CHAT}"')
    sign_in(person)
    time.sleep(2)
    command(person, f'block "{CHAT}" open.test')
    time.sleep(3)
    check("it restricts an app that people have chosen, and nobody has to approve that",
          not is_asked(person, 1) and has_rule(person, f"block {CHAT} open.test"))
    person.key("meta_l", "n")
    check("a notification says so", person.sees("has restricted chat", 5))
    person.picture("notification")
    person.describe()
    person.key("esc")
    command(person, f'block "{GAME}" open.test')
    check("any other app needs an approval", is_asked(person))
    person.key("esc")
    time.sleep(1)
    command(person, "undo")
    time.sleep(3)
    check("undo takes it back, without an approval", not has_rule(person, f"block {CHAT} open.test"))


def try_files(person):
    title("Files and the clipboard")
    start_menu(person)
    person.click_on("Advanced", window=WINDOW)
    person.click_on("Add an app…", window=WINDOW)
    check("the dialog to choose an app comes", person.find("", {"Dialog"}, 10, FILES_DIALOG))
    person.type(f"{GAME}\n")
    sign_in(person)
    check("the app that someone has chosen is on the list", person.find("game", {"CheckBox"}, 10, WINDOW))
    person.click_on("Settings", window=WINDOW)
    scroll_to(person, "Save to a file…")
    person.click_on("Save to a file…", window=WINDOW)
    check("the dialog to save the state comes", person.find("", {"Dialog"}, 10, FILES_DIALOG))
    person.type("C:\\Users\\Public\\state.txt\n")
    time.sleep(2)
    check("the file is there", "Saved by Doorman" in person.run("Get-Content C:\\Users\\Public\\state.txt -TotalCount 1", 30, quiet=True))
    person.click_on("Terminal and AI", window=WINDOW)
    person.click_on("Copy the instructions", window=WINDOW)
    time.sleep(1)
    person.as_user("conhost.exe", "--headless powershell.exe -NoProfile -Command Get-Clipboard -Raw > C:\\Users\\Public\\copied.txt")
    time.sleep(3)
    check("the instructions for an AI are in the clipboard",
          "doorman" in person.run("Get-Content C:\\Users\\Public\\copied.txt -Raw", 30, quiet=True))


def try_state(person):
    title("The state of the protection")
    start_menu(person)
    person.click_on("Advanced", window=WINDOW)
    person.click_on("Settings", window=WINDOW)
    person.click_on("Strict mode", window=WINDOW)
    sign_in(person)
    time.sleep(3)
    check("strict mode is on", "strict" in person.run(r"(Get-ChildItem C:\ProgramData\Doorman).Name", 30, quiet=True))
    person.run("Stop-Process -Name doorman -Force", 30, quiet=True)
    time.sleep(2)
    check("nothing connects after a crash", not gets(person, GAME))
    person.click_on("Default", window=WINDOW)
    check("the window says so", person.sees("So nothing can connect until it runs again.", 10))
    person.click_on("Start Doorman…", window=WINDOW)
    time.sleep(4)
    person.picture("start")
    person.key("alt", "y")  # Windows asks on a desktop of its own, where nobody else can look or click
    time.sleep(6)
    check("after a click and an approval, it runs", "Running" in service(person) and gets(person, GAME))


def try_costs(person):
    title("What it costs while nobody looks")
    person.run("Stop-Process -Name doorman-menu -Force; Start-Sleep 1", 30, quiet=True)
    start_menu(person, "at-sign-in")
    time.sleep(20)
    said = person.run(r"""
    $all = 'doorman', 'doorman-menu'
    $before = $all | ForEach-Object { (Get-Process $_).TotalProcessorTime.TotalMilliseconds }
    Start-Sleep 40
    $after = $all | ForEach-Object { (Get-Process $_).TotalProcessorTime.TotalMilliseconds }
    foreach ($i in 0, 1) { '{0}: {1:0.00} % of one processor, {2:0} MB' -f $all[$i], (($after[$i] - $before[$i]) / 400), ((Get-Process $all[$i]).PrivateMemorySize64 / 1MB) }
    """, 90)
    shares = [float(line.split(": ")[1].split(" %")[0]) for line in said.splitlines() if " % of" in line]
    check("less than 0.5 % of one processor", len(shares) == 2 and sum(shares) < 0.5)


TRIALS = try_icon, try_window, try_menu, try_question, try_limit, try_ai, try_files, try_state, try_costs


def try_all(person, trials=TRIALS):
    for trial in trials:
        before = len(failed)
        try:
            trial(person)
        except Exception as error:  # the next one can still work
            check(f"{trial.__name__}: {error!r}", False)
        if len(failed) > before:
            person.look()
            person.describe()
            person.picture(trial.__name__)


if __name__ == "__main__":
    person = Person(sys.argv[1])
    title("Windows")
    person.install()
    install(person)
    try_all(person)
    finish()
