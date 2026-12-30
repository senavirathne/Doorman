import subprocess


def picture(name, quality=45):
    ppm = lab.work / "screen.ppm"
    lab.qmp("screendump", filename=str(ppm))
    time.sleep(0.4)
    subprocess.run(["convert", ppm, "-quality", str(quality), lab.work / "screen.webp"], check=True)
    lab.pictures.append((name, (lab.work / "screen.webp").read_bytes()))
    print(f"[picture {name}]", flush=True)


lab.picture = picture  # smaller ones
lab.run("Remove-Item C:\\trial\\ask.txt -ErrorAction SilentlyContinue; Start-Process C:\\trial\\look.exe 'ask system 100 0 \"Doorman is trying to block curl everywhere.\"' -WindowStyle Hidden", 60, quiet=True)
time.sleep(4)
lab.click(478, 506)
time.sleep(2)
lab.picture("choices")
lab.key("tab")
lab.picture("choices-tab")
lab.key("down")
time.sleep(1)
lab.picture("choices-down")
lab.key("ret")
time.sleep(2)
lab.picture("choices-enter")
lab.type("482915")
time.sleep(4)
lab.picture("choices-pin")
lab.run("Get-Content C:\\trial\\ask.txt")
