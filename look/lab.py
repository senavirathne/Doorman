#!/usr/bin/env python3
"""lab.py <folder> <hours>: keeps a desktop Windows 11 ready, and runs look/task.py on it whenever the branch has a new one.

What a task prints, and its pictures, become check runs of its commit. A log can only be read when its job is over."""

import base64
import contextlib
import hashlib
import io
import json
import os
import subprocess
import sys
import time
import traceback
from pathlib import Path

sys.path.insert(0, "trial/vm")
from vm import Machine  # noqa: E402

work, hours = Path(sys.argv[1]), float(sys.argv[2])
PART = 60_000  # letters that one check run takes
KEYS = {" ": "spc", "-": "minus", ".": "dot", ",": "comma", "/": "slash", "\\": "backslash", ";": "semicolon", "=": "equal",
        "'": "apostrophe", "[": "bracket_left", "]": "bracket_right", "\n": "ret", "\t": "tab"}
SHIFTED = {"_": "minus", ":": "semicolon", '"': "apostrophe", "?": "slash", "+": "equal", "!": "1", "@": "2", "#": "3", "$": "4",
           "%": "5", "&": "7", "*": "8", "(": "9", ")": "0", "|": "backslash", "<": "comma", ">": "dot"}


def shell(*words, **options):
    return subprocess.run(words, check=True, capture_output=True, text=True, **options).stdout


class Lab(Machine):
    pictures = []

    def picture(self, name, quality=70):
        """What the screen shows now."""
        ppm = self.work / "screen.ppm"
        self.qmp("screendump", filename=str(ppm))
        time.sleep(0.4)
        subprocess.run(["convert", ppm, "-quality", str(quality), self.work / "screen.webp"], check=True)
        self.pictures.append((name, (self.work / "screen.webp").read_bytes()))
        print(f"[picture {name}]", flush=True)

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

    def size(self):
        self.qmp("screendump", filename=str(self.work / "size.ppm"))
        time.sleep(0.3)
        with open(self.work / "size.ppm", "rb") as file:
            return [int(number) for number in (file.readline(), file.readline())[1].split()]

    def as_user(self, program, words="", highest=False):
        """Starts a program on the desktop of the person who is logged in."""
        level = "Highest" if highest else "Limited"
        self.run(f"""
        $action = New-ScheduledTaskAction -Execute '{program}' {f"-Argument '{words}'" if words else ""}
        $who = New-ScheduledTaskPrincipal -UserId tester -LogonType Interactive -RunLevel {level}
        $how = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -ExecutionTimeLimit 0 -MultipleInstances Parallel
        Register-ScheduledTask Lab -Action $action -Principal $who -Settings $how -Force | Out-Null
        Start-ScheduledTask Lab
        """, 60, quiet=True)

    def give(self, *files):
        """Copies files into C:\\trial."""
        for file in files:
            name = Path(file).name
            (self.work / "files" / name).write_bytes(Path(file).read_bytes())
            self.run(f"curl.exe --silent --fail --output C:\\trial\\{name} http://192.168.100.1:8000/{name}", 60, quiet=True)


def report(commit, title, text, pictures=()):
    parts = [("text", text[start:start + PART]) for start in range(0, max(len(text), 1), PART)]
    for name, data in pictures:
        letters = base64.b64encode(data).decode()
        pieces = [letters[start:start + PART] for start in range(0, len(letters), PART)]
        parts += [(f"{name}.webp {number}/{len(pieces)}", piece) for number, piece in enumerate(pieces, 1)]
    for number, (name, part) in enumerate(parts):
        run = {"name": f"lab {title} {number:02}", "head_sha": commit, "status": "completed", "conclusion": "neutral",
               "output": {"title": name, "summary": name, "text": part or "nothing"}}
        shell("gh", "api", "-X", "POST", f"repos/{os.environ['GITHUB_REPOSITORY']}/check-runs", "--input", "-", input=json.dumps(run))


def main():
    lab, end, last = Lab(work), time.time() + hours * 3600, None
    first = shell("git", "rev-parse", "HEAD").strip()
    try:
        lab.install()
        lab.run("Expand-Archive C:\\trial\\powershell.zip C:\\trial\\powershell -ErrorAction SilentlyContinue")
    except Exception:
        lab.picture("not-installed")
        report(first, "start", traceback.format_exc(), lab.pictures)
        raise
    lab.picture("ready")
    report(first, "start", "ready", lab.pictures)
    while time.time() < end:
        try:
            shell("git", "fetch", "-q", "origin", "windows")
            task = shell("git", "show", "FETCH_HEAD:look/task.py")
            commit = shell("git", "rev-parse", "FETCH_HEAD").strip()
        except subprocess.CalledProcessError as error:
            print(error.stderr, flush=True)
            time.sleep(10)
            continue
        key = hashlib.sha256(task.encode()).hexdigest()
        if key == last:
            time.sleep(4)
            continue
        last, lab.pictures, output, start = key, [], io.StringIO(), time.time()
        shell("git", "checkout", "-q", "-f", commit)
        with contextlib.redirect_stdout(output):
            try:
                exec(compile(task, "look/task.py", "exec"), {"lab": lab, "work": work, "shell": shell, "time": time, "Path": Path})
            except Exception:
                print(traceback.format_exc())
                with contextlib.suppress(Exception):
                    lab.picture("failed")
        print(output.getvalue(), flush=True)
        report(commit, f"{time.time() - start:.0f}s", output.getvalue(), lab.pictures)
        if "THE LAB CLOSES" in task:
            return


main()
