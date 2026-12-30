import importlib
import sys

import tools

importlib.reload(tools)
sys.path.insert(0, "trial/vm")
import checks
import interface

importlib.reload(checks)
importlib.reload(interface)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.run(f"""
foreach ($app in '{interface.CHAT}', '{interface.GAME}') {{ New-Item (Split-Path $app) -ItemType Directory -Force | Out-Null; Copy-Item C:\\Windows\\System32\\curl.exe $app -Force }}
Remove-Item C:\\Users\\tester\\AppData\\Local\\Doorman -Recurse -Force -ErrorAction SilentlyContinue
Get-ChildItem 'Registry::HKEY_USERS\\*\\Control Panel\\NotifyIconSettings\\*' -ErrorAction SilentlyContinue |
    Where-Object {{ $_.GetValue('ExecutablePath') -match 'doorman' }} | ForEach-Object {{ Remove-ItemProperty $_.PSPath IsPromoted -ErrorAction SilentlyContinue }}
""", 60, quiet=True)
t.open_eyes()
interface.try_all(t)
print(f"\n{len(checks.failed)} failed: {checks.failed}")
print("THE END")
# again, with the limit
