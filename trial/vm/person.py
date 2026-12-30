"""What a person does at the virtual machine: looks at the screen, clicks on things by their names, and types."""

import base64
import subprocess
import time
from collections import namedtuple
from pathlib import Path

from vm import HERE, Machine

KEYS = {" ": "spc", "-": "minus", ".": "dot", ",": "comma", "/": "slash", "\\": "backslash", ";": "semicolon", "=": "equal",
        "'": "apostrophe", "[": "bracket_left", "]": "bracket_right", "\n": "ret", "\t": "tab"}
SHIFTED = {"_": "minus", ":": "semicolon", '"': "apostrophe", "?": "slash", "+": "equal", "!": "1", "@": "2", "#": "3", "$": "4",
           "%": "5", "&": "7", "*": "8", "(": "9", ")": "0", "|": "backslash", "<": "comma", ">": "dot"}
EYES = "C:\\Users\\Public\\eyes"
CLICKABLE = {"Button", "Hyperlink", "CheckBox", "RadioButton", "MenuItem", "TabItem", "ListItem", "Edit", "ComboBox"}

# Windows by their class and their title.
TASKBAR, HIDDEN_ICONS = "Shell_TrayWnd", "TopLevelWindowForOverflowXamlIsland System tray overflow window."
WINDOW, MENU = "Doorman Doorman", "Doorman Doorman live"
QUESTION, SIGN_IN = "#32770", "Credential Dialog Xaml Host"

# The place is the middle.
Thing = namedtuple("Thing", "window kind state name x y width height")


class Person(Machine):
    def key(self, *codes):
        """Presses these together, such as `meta_l`, `r`."""
        self.qmp("send-key", keys=[{"type": "qcode", "data": code} for code in codes])
        time.sleep(0.12)

    def type(self, text):
        for letter in text:
            if letter in KEYS:
                self.key(KEYS[letter])
            elif letter in SHIFTED:
                self.key("shift", SHIFTED[letter])
            elif letter.isupper():
                self.key("shift", letter.lower())
            else:
                self.key(letter)

    def point(self, x, y):
        """Moves the pointer there, in the pixels of the screen."""
        width, height = self.size()
        self.qmp("input-send-event", events=[{"type": "abs", "data": {"axis": axis, "value": round(value * 32767 / size)}}
                                             for axis, value, size in (("x", x, width), ("y", y, height))])
        time.sleep(0.2)

    def click(self, x, y, button="left"):
        self.point(x, y)
        for is_down in (True, False):
            self.qmp("input-send-event", events=[{"type": "btn", "data": {"down": is_down, "button": button}}])
            time.sleep(0.1)

    def scroll(self, steps):
        """Turns the wheel, down if there are more than 0 steps."""
        for _ in range(abs(steps)):
            for is_down in (True, False):
                button = "wheel-down" if steps > 0 else "wheel-up"
                self.qmp("input-send-event", events=[{"type": "btn", "data": {"down": is_down, "button": button}}])
            time.sleep(0.1)

    def size(self):
        file = self.work / "size.ppm"
        self.qmp("screendump", filename=str(file))
        time.sleep(0.3)
        with open(file, "rb") as picture:
            return [int(number) for number in (picture.readline(), picture.readline())[1].split()]

    def as_user(self, program, words="", highest=False):
        """Starts a program on the desktop of the person who is logged in."""
        level = "Highest" if highest else "Limited"
        self.run(f"""
        $action = New-ScheduledTaskAction -Execute '{program}' {f"-Argument '{words}'" if words else ""}
        $who = New-ScheduledTaskPrincipal -UserId tester -LogonType Interactive -RunLevel {level}
        $how = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -ExecutionTimeLimit 0 -MultipleInstances Parallel
        Register-ScheduledTask Person -Action $action -Principal $who -Settings $how -Force | Out-Null
        Start-ScheduledTask Person
        """, 60, quiet=True)

    def give(self, file, folder="C:\\trial"):
        """Copies a file into the Windows."""
        file = Path(file)
        place = self.work / "files" / file.name
        if file != place:
            place.write_bytes(file.read_bytes())
        self.run(f"curl.exe --silent --fail --output '{folder}\\{file.name}' http://192.168.100.1:8000/{file.name}", 60, quiet=True)

    def open_eyes(self):
        """From now on, the person can see. Eyes from before would answer too."""
        self.give(HERE / "eyes.ps1")
        self.run(f"""
        Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'" | Where-Object CommandLine -match 'eyes.ps1' |
            ForEach-Object {{ Stop-Process $_.ProcessId -Force }}
        Remove-Item {EYES} -Recurse -Force -ErrorAction SilentlyContinue
        """, 30, quiet=True)
        self.as_user("conhost.exe", "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\\trial\\eyes.ps1")
        self.run(f"foreach ($i in 1..150) {{ if (Test-Path {EYES}\\ready) {{ break }}; Start-Sleep -Milliseconds 200 }}", 50, quiet=True)

    def look(self):
        """All that is on the screen."""
        said = self.run(f"""
        New-Item {EYES}\\ask | Out-Null
        foreach ($i in 1..300) {{ if (-not (Test-Path {EYES}\\ask)) {{ break }}; Start-Sleep -Milliseconds 50 }}
        [Convert]::ToBase64String([IO.File]::ReadAllBytes('{EYES}\\answer.txt'))
        """, 40, quiet=True)
        self.seen = base64.b64decode(said.strip()).decode("utf-8-sig").splitlines()
        window, things = "", []
        for line in self.seen:
            if line.startswith("== "):
                window = line[3:].strip()
            elif line.count("|") >= 6:
                kind, state, *box, name = line.split("|", 6)
                x, y, width, height = map(int, box)
                things.append(Thing(window, kind, state, name, x + width // 2, y + height // 2, width, height))
        return things

    def find(self, name, kinds=CLICKABLE, seconds=15, window=None):
        """The first thing with this name, or else with a name that has this in it. Waits for it, and returns None if it doesn't
        come."""
        end = time.time() + seconds
        while True:
            fits = [thing for thing in self.look()
                    if name in thing.name and (not kinds or thing.kind in kinds) and window in (None, thing.window)]
            if fits:
                return next((thing for thing in fits if thing.name == name), fits[0])
            if time.time() > end:
                return None
            time.sleep(0.3)

    def sees(self, text, seconds=15):
        return self.find(text, None, seconds) is not None

    def misses(self, text, seconds=15):
        """Whether the text goes away."""
        end = time.time() + seconds
        while time.time() < end:
            if not any(text in thing.name for thing in self.look()):
                return True
            time.sleep(0.3)
        return False

    def click_on(self, name, button="left", seconds=15, window=None):
        thing = self.find(name, seconds=seconds, window=window)
        if thing is None:
            self.describe()
            raise AssertionError(f"there is no {name!r}")
        self.click(thing.x, thing.y, button)
        return thing

    def describe(self):
        """Prints what the person has seen last, for whoever reads the log."""
        for line in self.seen:
            print(f"        {line}" if line.startswith("==") else f"          {'|'.join(line.split('|')[i] for i in (0, 1, 6))}"
                  if line.count("|") >= 6 else f"        {line}")

    def sharp_picture(self, name):
        """What the screen shows, in all its pixels, as a file."""
        self.qmp("screendump", filename=str(self.work / "screen.ppm"))
        time.sleep(0.4)
        file = self.work / f"{name}.webp"
        subprocess.run(["convert", self.work / "screen.ppm", "-quality", "60", file], check=True)
        return file
