import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.open_eyes()
CHAT = "C:\\Program Files\\My Chat\\chat.exe"
OTHER = "C:\\Program Files\\Other App\\other.exe"
t.run(f"""
foreach ($app in '{CHAT}', '{OTHER}') {{ New-Item (Split-Path $app) -ItemType Directory -Force | Out-Null; Copy-Item C:\\Windows\\System32\\curl.exe $app -Force }}
""", 30, quiet=True)


def step(name, action):
    """A failure is not the end of the trial."""
    print(f"\n==== {name}", flush=True)
    try:
        action()
    except Exception as error:
        print(f"FAILED: {error!r}", flush=True)
        t.look()
        t.describe()
        t.picture("failed-" + name.replace(" ", "-"))


def start(program, address="http://open.test/", seconds=60):
    """Without a window, and its answer goes to a file."""
    line = f'"{program}" --silent --show-error --max-time {seconds} {address} > C:\\Users\\Public\\app.txt 2>&1'
    t.run(f"Remove-Item C:\\Users\\Public\\app.txt -ErrorAction SilentlyContinue; Set-Content C:\\Users\\Public\\app.cmd '@{line}'", 30, quiet=True)
    t.as_user("conhost.exe", "--headless cmd.exe /c C:\\Users\\Public\\app.cmd")


def app_says():
    return t.run("Get-Content C:\\Users\\Public\\app.txt -Raw", 30, quiet=True)


def button(name):
    """Of a dialog that belongs to Windows itself, so only its place is known."""
    thing = t.find(name, {"Button"}, 10)
    assert thing, f"no button {name}"
    t.click(thing.x, thing.y)


def rules():
    t.run(f"{tools.DOORMAN} rules", 30)


def allow_always():
    t.run(f"{tools.DOORMAN} kind Default ask; {tools.DOORMAN} allow C:\\Windows\\System32\\svchost.exe", 30)
    start(CHAT)
    time.sleep(3)
    t.picture("question")
    t.look()
    t.describe()
    button("Allow")
    time.sleep(3)
    t.picture("question-approval")
    t.type(tools.PASSWORD + "\n")
    time.sleep(3)
    print("the app says:", app_says())
    rules()


def block_with_return():
    start(OTHER)
    time.sleep(3)
    thing = t.find("Doorman", {"Dialog"}, 10)
    t.click(thing.x, thing.y - 60)  # into the dialog, not on a button
    t.key("ret")
    time.sleep(3)
    t.picture("question-return")
    t.key("esc")
    time.sleep(2)
    print("the app says:", app_says())
    rules()


def nobody_answers():
    start(OTHER, "http://office.test/", 90)
    time.sleep(20)
    print("the question is still there:", bool(t.find("Doorman", {"Dialog"}, 1)))
    t.run(f"{tools.DOORMAN} status | Select-Object -First 12", 30)
    t.run(f"{tools.DOORMAN} allow '{OTHER}'; Start-Sleep 2", 30)
    print("after an answer in the terminal, it is gone:", t.find("Doorman", {"Dialog"}, 2) is None)
    print("the app says:", app_says())


def data_limit():
    t.run(f"{tools.DOORMAN} limit Default 50 MB a day", 30)
    start(CHAT, "http://open.test/big")
    time.sleep(8)
    t.picture("notice")
    t.look()
    t.describe()
    t.run(f"{tools.DOORMAN} limit Default none; Start-Sleep 3", 30)
    print("the notice is gone with the limit:", t.find("Doorman", {"Dialog"}, 2) is None)


def scope_of_ais():
    t.as_person(f'add-ai-app "{CHAT}"')
    time.sleep(3)
    t.picture("ai-app")
    t.type(tools.PASSWORD + "\n")
    time.sleep(3)
    t.says()
    t.as_person(f'block "{CHAT}" open.test')
    time.sleep(4)
    print("nobody is asked:", t.find("", {"Dialog"}, 1) is None)
    t.says()
    rules()
    t.as_person("ai-changes")
    time.sleep(3)
    t.says()
    t.as_person("undo")
    time.sleep(3)
    t.says()
    rules()


for name, action in [("allow always", allow_always), ("Return blocks", block_with_return), ("nobody answers", nobody_answers),
                     ("a data limit", data_limit), ("the scope of AIs", scope_of_ais)]:
    step(name, action)
t.run(f"{tools.DOORMAN} kind Default block-list", 30)
print("THE END")
