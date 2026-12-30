"""What the tasks for the laboratory share: a person at the machine, who also builds and installs Doorman."""

import importlib
import json
import subprocess
import time
from pathlib import Path

import person

importlib.reload(person)

HOME = "C:\\Program Files\\Doorman"
DOORMAN = f"& '{HOME}\\doorman.exe'"
PASSWORD = "Only-For-Tests-1"
FAST = ["--config", "profile.release.lto=false", "--config", "profile.release.codegen-units=16", "--config", "profile.release.incremental=true"]


class Tools(person.Person):
    TASKBAR, HIDDEN_ICONS, WINDOW, MENU = person.TASKBAR, person.HIDDEN_ICONS, person.WINDOW, person.MENU

    def __init__(self, lab):
        self.__dict__ = lab.__dict__  # it is the same machine
        self.pictures = lab.pictures  # and the same report

    def picture(self, name, *_):
        """For the report. `run` also calls this if there is no result."""
        self.pictures.append((name, self.sharp_picture("screen").read_bytes()))
        print(f"[picture {name}]", flush=True)

    def follow(self, name, seconds):
        """Takes a picture whenever something on the screen has changed, for so long."""
        start, before = time.time(), None
        while (now := time.time() - start) < seconds:
            ppm = self.work / "follow.ppm"
            self.qmp("screendump", filename=str(ppm))
            time.sleep(0.3)
            data = ppm.read_bytes()
            dots = data[: -(len(data) // 12)][15::31]  # without the bar with the clock
            if before is None or len(dots) != len(before) or sum(a != b for a, b in zip(before, dots)) > len(dots) // 400:
                before = dots
                self.picture(f"{name}-{now:04.1f}s")

    def wake(self):
        """Starts Windows again if it has switched itself off, or if nobody there takes tasks any more."""
        if self.process.poll() is not None:
            print("Windows has switched itself off, so it starts again")
            self.start()
            self.wait_until_ready(400)
            time.sleep(30)
            return
        try:
            self.run("'here'", 20, quiet=True)
        except TimeoutError:
            print("nobody answers, so Windows starts again")
            self.restart()

    def restart(self):
        self.qmp("system_reset")
        self.wait_until_ready(400)
        time.sleep(30)  # until the desktop is there

    def answer_quickly(self):
        """The small internet from before the correction refuses questions for unknown names."""
        for cable in "1", "2":
            subprocess.run(["trial/vm/place.sh", cable, cable], check=True)
        time.sleep(10)

    def build(self):
        start = time.time()
        words = ["cargo", "build", "--release", "--target", "x86_64-pc-windows-gnu", "--bins", *FAST]
        result = subprocess.run(words, capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(result.stderr[-3000:])
        print(f"built after {time.time() - start:.0f} s")

    def run_test(self, folder, name):
        """A file of tests from a folder of this repository, in the Windows here."""
        words = ["cargo", "test", "--no-run", "--message-format=json", "--manifest-path", f"{folder}/Cargo.toml",
                 "--target", "x86_64-pc-windows-gnu", "--test", name]
        result = subprocess.run(words, capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(result.stderr[-3000:])
        built = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
        program = Path([it["executable"] for it in built if it.get("executable")][-1])
        self.give(program)
        self.run(f"& C:\\trial\\{program.name} --nocapture --test-threads 1", 120)

    def install(self, rules="allow * *"):
        """Doorman as a service, with the programs of this commit."""
        self.run(f"""
        New-Item C:\\ProgramData\\Doorman -ItemType Directory -Force | Out-Null
        Stop-Process -Name doorman-menu, doorman-approval, doorman, look, SystemSettings -Force -ErrorAction SilentlyContinue
        if (Get-Service Doorman -ErrorAction SilentlyContinue) {{ Stop-Service Doorman; sc.exe delete Doorman | Out-Null; Start-Sleep 1 }}
        Remove-Item C:\\ProgramData\\Doorman\\doorman.* -Recurse -Force -ErrorAction SilentlyContinue
        '{rules}' | Set-Content -Encoding ascii C:\\ProgramData\\Doorman\\doorman.rules
        New-Item '{HOME}' -ItemType Directory -Force | Out-Null
        """, 60, quiet=True)
        built = Path("target/x86_64-pc-windows-gnu/release")
        for name in "doorman", "doorman-approval", "doorman-menu":
            self.give(built / f"{name}.exe", HOME)
        self.give(next(built.glob("build/**/x64/WebView2Loader.dll")), HOME)
        self.give(self.work / "files" / "wintun.dll", HOME)
        said = self.run(f"""
        New-Service Doorman -BinaryPathName '"{HOME}\\doorman.exe" run' -StartupType Automatic -DependsOn BFE | Out-Null
        Start-Service Doorman
        Start-Sleep 4
        (Get-Service Doorman).Status
        """, 60)
        assert "Running" in said, "the service doesn't run"

    def run_with_log(self):
        """The firewall as a task of Windows instead of a service, so that its log goes to a file."""
        self.run(f"""
        Stop-Service Doorman
        $action = New-ScheduledTaskAction -Execute cmd.exe -Argument '/c ""{HOME}\\doorman.exe" run > C:\\trial\\doorman.txt 2>&1"'
        $who = New-ScheduledTaskPrincipal -UserId SYSTEM -LogonType ServiceAccount -RunLevel Highest
        Register-ScheduledTask Firewall -Action $action -Principal $who -Force | Out-Null
        Start-ScheduledTask Firewall
        Start-Sleep 5
        """, 60)

    def as_person(self, words):
        """Runs a command in a terminal of the person, without rights."""
        out = "C:\\Users\\Public\\out.txt"
        self.run(f"Remove-Item {out} -ErrorAction SilentlyContinue", 30, quiet=True)
        self.as_user("cmd.exe", f'/c ""{HOME}\\doorman.exe" {words} > {out} 2>&1 & echo ended >> {out}"')

    def says(self):
        return self.run("Get-Content C:\\Users\\Public\\out.txt", 30)

    def show_icon(self):
        """What a person does in the settings of the taskbar."""
        self.run("""
        Get-ChildItem 'Registry::HKEY_USERS\\*\\Control Panel\\NotifyIconSettings\\*' -ErrorAction SilentlyContinue |
            Where-Object { $_.GetValue('ExecutablePath') -match 'doorman' } | ForEach-Object { Set-ItemProperty $_.PSPath IsPromoted 1; 'the icon is visible' }
        """, 60)
        time.sleep(2)
