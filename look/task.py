import subprocess


def picture(name, quality=45):
    ppm = lab.work / "screen.ppm"
    lab.qmp("screendump", filename=str(ppm))
    time.sleep(0.4)
    subprocess.run(["convert", ppm, "-quality", str(quality), lab.work / "screen.webp"], check=True)
    lab.pictures.append((name, (lab.work / "screen.webp").read_bytes()))
    print(f"[picture {name}]", flush=True)


lab.picture = picture  # smaller ones
def ask(name, flags, error, text, answer):
    print(f"\n==== {name}")
    lab.run(f"Remove-Item C:\\trial\\ask.txt -ErrorAction SilentlyContinue; Start-Process C:\\trial\\look.exe 'ask system {flags} {error} \"{text}\"' -WindowStyle Hidden", 60, quiet=True)
    time.sleep(4)
    lab.picture(name)
    lab.type(answer + "\n")
    time.sleep(3)
    lab.run("Get-Content C:\\trial\\ask.txt; Stop-Process -Name look -ErrorAction SilentlyContinue")


lab.click(713, 412)
time.sleep(7)
lab.picture("set-up-1")
lab.type("Only-For-Tests-1\n")
time.sleep(7)
lab.picture("set-up-2")
lab.type("482915\t482915")
time.sleep(1)
lab.picture("set-up-3")
lab.type("\n")
time.sleep(12)
lab.picture("set-up-4")
ask("with-pin", "100", "0", "Doorman is trying to block curl everywhere.", "482915")
