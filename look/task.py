import subprocess

shell("cargo", "build", "--release", "--target", "x86_64-pc-windows-gnu", cwd="look/approval")
lab.run("Stop-Process -Name look -ErrorAction SilentlyContinue", quiet=True)
lab.give("look/approval/target/x86_64-pc-windows-gnu/release/look.exe")
lab.run("& C:\\trial\\look.exe who; whoami; Get-Process explorer | Format-Table Id, SessionId")


def ask(name, token, flags, answer):
    """Starts the question, takes a picture, and answers it with the keyboard."""
    print(f"\n==== {name}")
    lab.run(f"Remove-Item C:\\trial\\ask.txt -ErrorAction SilentlyContinue; Start-Process C:\\trial\\look.exe 'ask {token} {flags} \"Let Mail connect to every address, for an hour\"' -WindowStyle Hidden", 60, quiet=True)
    time.sleep(6)
    lab.picture(name)
    lab.run("Get-Process | Where-Object SessionId -gt 0 | Where-Object Name -match 'look|Cred|consent' | Format-Table Name, Id, SessionId, @{ n = 'User'; e = { (Get-CimInstance Win32_Process -Filter \"ProcessId = $($_.Id)\" | Invoke-CimMethod -MethodName GetOwner).User } }")
    lab.type(answer)
    time.sleep(1)
    lab.picture(name + "-typed")
    lab.type("\n")
    time.sleep(5)
    lab.run("Get-Content C:\\trial\\ask.txt; Stop-Process -Name look -ErrorAction SilentlyContinue")
    lab.key("esc")
    time.sleep(1)


for token in "system", "linked", "high", "user":
    for flags in ("100", "200", "0") if token == "system" else ("200",):
        ask(f"{token}-{flags}", token, flags, "Only-For-Tests-1")
ask("system-1100", "system", "1100", "Only-For-Tests-1")
