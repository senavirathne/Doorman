"""What the tasks for the laboratory share."""

import subprocess
import time
from pathlib import Path

HOME = "C:\\Program Files\\Doorman"
FAST = ["--config", "profile.release.lto=false", "--config", "profile.release.codegen-units=16", "--config", "profile.release.incremental=true"]


class Tools:
    def __init__(self, lab):
        self.lab, self.work = lab, lab.work
        lab.picture = self.picture  # smaller ones than those of the laboratory itself

    def picture(self, name, quality=60):
        ppm = self.work / "screen.ppm"
        self.lab.qmp("screendump", filename=str(ppm))
        time.sleep(0.4)
        subprocess.run(["convert", ppm, "-quality", str(quality), self.work / "screen.webp"], check=True)
        self.lab.pictures.append((name, (self.work / "screen.webp").read_bytes()))
        print(f"[picture {name}]", flush=True)

    def follow(self, name, seconds):
        """Takes a picture whenever something on the screen has changed, for so long."""
        start, before = time.time(), None
        while (now := time.time() - start) < seconds:
            ppm = self.work / "follow.ppm"
            self.lab.qmp("screendump", filename=str(ppm))
            time.sleep(0.3)
            dots = ppm.read_bytes()[:-1280 * 3 * 60][15::31]  # without the bar with the clock
            if before is None or sum(a != b for a, b in zip(before, dots)) > len(dots) // 400:
                before = dots
                self.picture(f"{name}-{now:04.1f}s")

    def wake(self):
        """Restarts Windows if nobody there takes tasks any more."""
        try:
            self.lab.run("'here'", 20, quiet=True)
        except TimeoutError:
            print("nobody answers, so Windows starts again")
            self.restart()

    def restart(self):
        self.lab.qmp("system_reset")
        self.lab.wait_until_ready(400)
        time.sleep(30)  # until the desktop is there

    def build(self):
        start = time.time()
        words = ["cargo", "build", "--release", "--target", "x86_64-pc-windows-gnu", "--bins", *FAST]
        result = subprocess.run(words, capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(result.stderr[-3000:])
        print(f"built after {time.time() - start:.0f} s")

    def give(self, source, folder=HOME):
        """Copies a file into the Windows."""
        place = self.work / "files" / source.name
        if source != place:
            place.write_bytes(source.read_bytes())
        self.lab.run(f"curl.exe --silent --fail --output '{folder}\\{source.name}' http://192.168.100.1:8000/{source.name}", 60, quiet=True)

    def install(self):
        """Doorman as a service, with the programs of this commit."""
        self.lab.run(f"""
        New-Item C:\\ProgramData\\Doorman -ItemType Directory -Force | Out-Null
        if (-not (Test-Path C:\\ProgramData\\Doorman\\doorman.rules)) {{ 'allow * *' | Set-Content -Encoding ascii C:\\ProgramData\\Doorman\\doorman.rules }}
        Stop-Process -Name doorman-menu, doorman-approval, doorman, look, SystemSettings -Force -ErrorAction SilentlyContinue
        if (Get-Service Doorman -ErrorAction SilentlyContinue) {{ Stop-Service Doorman; sc.exe delete Doorman | Out-Null; Start-Sleep 1 }}
        New-Item '{HOME}' -ItemType Directory -Force | Out-Null
        """, 60, quiet=True)
        built = Path("target/x86_64-pc-windows-gnu/release")
        for name in "doorman", "doorman-approval", "doorman-menu":
            self.give(built / f"{name}.exe")
        self.give(next(built.glob("build/**/x64/WebView2Loader.dll")))
        self.give(self.work / "files" / "wintun.dll")
        said = self.lab.run(f"""
        New-Service Doorman -BinaryPathName '"{HOME}\\doorman.exe" run' -StartupType Automatic -DependsOn BFE | Out-Null
        Start-Service Doorman
        Start-Sleep 4
        (Get-Service Doorman).Status
        """, 60)
        assert "Running" in said, "the service doesn't run"

    def run_with_log(self):
        """The firewall as a task of Windows instead of a service, so that its log goes to a file."""
        self.lab.run(f"""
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
        self.lab.run(f"Remove-Item {out} -ErrorAction SilentlyContinue", 30, quiet=True)
        self.lab.as_user("cmd.exe", f'/c ""{HOME}\\doorman.exe" {words} > {out} 2>&1 & echo ended >> {out}"')
        time.sleep(4)

    def says(self):
        return self.lab.run("Get-Content C:\\Users\\Public\\out.txt", 30)

    def show_icon(self):
        """Windows hides new icons beside the clock until someone drags them out."""
        self.lab.run("""
        Get-ChildItem 'Registry::HKEY_USERS\\*\\Control Panel\\NotifyIconSettings\\*' -ErrorAction SilentlyContinue |
            Where-Object { $_.GetValue('ExecutablePath') -match 'doorman' } | ForEach-Object { Set-ItemProperty $_.PSPath IsPromoted 1; 'the icon is visible' }
        """, 60)
        time.sleep(2)
