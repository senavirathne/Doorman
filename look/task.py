import subprocess


def picture(name, quality=45):
    ppm = lab.work / "screen.ppm"
    lab.qmp("screendump", filename=str(ppm))
    time.sleep(0.4)
    subprocess.run(["convert", ppm, "-quality", str(quality), lab.work / "screen.webp"], check=True)
    lab.pictures.append((name, (lab.work / "screen.webp").read_bytes()))
    print(f"[picture {name}]", flush=True)


lab.picture = picture
start = time.time()
shell("cargo", "build", "--release", "--target", "x86_64-pc-windows-gnu", "--bins")
print(f"built after {time.time() - start:.0f} s")
lab.run("""
Stop-Process -Name look, SystemSettings -ErrorAction SilentlyContinue
if (Get-Service Doorman -ErrorAction SilentlyContinue) { Stop-Service Doorman; sc.exe delete Doorman | Out-Null; Start-Sleep 1 }
New-Item 'C:\\Program Files\\Doorman' -ItemType Directory -Force | Out-Null
""", quiet=True)
for name in "doorman.exe", "doorman-approval.exe", "wintun.dll":
    source = Path("target/x86_64-pc-windows-gnu/release") / name if name.endswith(".exe") else work / "files" / name
    if source != work / "files" / name:
        (work / "files" / name).write_bytes(source.read_bytes())
    lab.run(f"curl.exe --silent --fail --output 'C:\\Program Files\\Doorman\\{name}' http://192.168.100.1:8000/{name}", 60, quiet=True)
lab.run("""
sc.exe create Doorman binPath= '"C:\\Program Files\\Doorman\\doorman.exe" run' start= auto depend= BFE
sc.exe start Doorman | Out-Null
Start-Sleep 5
Get-Service Doorman | Format-Table Status, Name
Get-ChildItem 'C:\\Program Files\\Doorman', C:\\ProgramData\\Doorman | Format-Table Name, Length
""")


def as_person(words):
    """Runs the command in a terminal of the person, without rights."""
    line = f'/c ""C:\\Program Files\\Doorman\\doorman.exe" {words} > C:\\Users\\Public\\out.txt 2>&1 & echo ended >> C:\\Users\\Public\\out.txt"'
    lab.run("Remove-Item C:\\Users\\Public\\out.txt -ErrorAction SilentlyContinue", quiet=True)
    lab.as_user("cmd.exe", line)
    time.sleep(4)


def says():
    lab.run("Get-Content C:\\Users\\Public\\out.txt")


print("\n==== reads without rights")
as_person("data")
says()
as_person("status")
says()

print("\n==== a change")
as_person("block C:\\Windows\\System32\\curl.exe")
lab.picture("change")
lab.type("not-this-one\n")
time.sleep(4)
lab.picture("change-wrong")
lab.type("Only-For-Tests-1\n")
time.sleep(4)
lab.picture("change-done")
says()
lab.run("& 'C:\\Program Files\\Doorman\\doorman.exe' rules")

print("\n==== cancelled")
as_person("block C:\\Windows\\System32\\ping.exe")
lab.key("esc")
time.sleep(3)
says()

print("\n==== many changes")
many = " ".join(f'"block C:\\Windows\\System32\\curl.exe {number}.example.com until 18:0{number % 10}"' for number in range(40))
as_person(f"do {many}")
lab.picture("list")
lab.type("\n")
time.sleep(4)
lab.picture("list-then")
lab.key("esc")
time.sleep(2)
says()

print("\n==== the program that asks goes away")
as_person("block C:\\Windows\\System32\\ping.exe")
lab.picture("leaves-before")
lab.run("Stop-Process -Name doorman -Force -ErrorAction SilentlyContinue; Start-Sleep 3; Get-Process | Where-Object SessionId -gt 0 | Where-Object Name -match 'doorman|Cred' | Format-Table Name, Id; Get-Service Doorman | Format-Table Status")
lab.picture("leaves-after")
