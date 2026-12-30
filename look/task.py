import subprocess


def picture(name, quality=45):
    ppm = lab.work / "screen.ppm"
    lab.qmp("screendump", filename=str(ppm))
    time.sleep(0.4)
    subprocess.run(["convert", ppm, "-quality", str(quality), lab.work / "screen.webp"], check=True)
    lab.pictures.append((name, (lab.work / "screen.webp").read_bytes()))
    print(f"[picture {name}]", flush=True)


lab.picture = picture  # smaller ones
shell("cargo", "build", "--release", "--target", "x86_64-pc-windows-gnu", cwd="look/approval")
lab.qmp("system_reset")
lab.wait_until_ready(400)
time.sleep(40)  # until the desktop is there
lab.give("look/approval/target/x86_64-pc-windows-gnu/release/look.exe")
Path(work / "files" / "desk.ps1").write_text("""
Set-ItemProperty 'HKCU:\\Control Panel\\Desktop' WallPaper ''
Set-ItemProperty 'HKCU:\\Control Panel\\Colors' Background '40 80 120'
Add-Type 'using System.Runtime.InteropServices; public class Desk { [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfo(uint a, uint b, string c, uint d); }'
[Desk]::SystemParametersInfo(20, 0, '', 3)
""")
lab.run("curl.exe --silent --output C:\\trial\\desk.ps1 http://192.168.100.1:8000/desk.ps1", quiet=True)
lab.as_user("powershell.exe", "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File C:\\trial\\desk.ps1")
time.sleep(5)


def ask(name, flags, error, text, answer):
    print(f"\n==== {name}")
    lab.run(f"Remove-Item C:\\trial\\ask.txt -ErrorAction SilentlyContinue; Start-Process C:\\trial\\look.exe 'ask system {flags} {error} \"{text}\"' -WindowStyle Hidden", 60, quiet=True)
    time.sleep(4)
    lab.picture(name)
    lab.type(answer + "\n")
    time.sleep(3)
    lab.run("Get-Content C:\\trial\\ask.txt; Stop-Process -Name look -ErrorAction SilentlyContinue")


ask("wrong", "100", "0", "Doorman is trying to block curl everywhere.", "not-this-one")
ask("again", "100", "1326", "Doorman is trying to block curl everywhere.", "Only-For-Tests-1")
lines = "|".join(f"{number}. block Google Chrome at example{number}.com and www.example{number}.com until 18:00" for number in range(1, 13))
ask("long", "100", "0", f"Doorman is trying to make these 12 changes:|{lines}||Asked by claude, Terminal", "Only-For-Tests-1")

lab.key("meta_l", "r")
time.sleep(2)
lab.type("ms-settings:signinoptions\n")
time.sleep(8)
lab.click(598, 349)
time.sleep(2)
lab.picture("sign-in options")
