import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
t.open_eyes()
SIGN_IN = "Credential Dialog Xaml Host"
PROCESSES = r"""
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Level {
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint rights, bool inherits, int id);
    [DllImport("advapi32.dll")] static extern bool OpenProcessToken(IntPtr process, uint rights, out IntPtr token);
    [DllImport("advapi32.dll")] static extern bool GetTokenInformation(IntPtr token, int what, IntPtr buffer, int size, out int length);
    [DllImport("advapi32.dll")] static extern IntPtr GetSidSubAuthority(IntPtr sid, int index);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    public static string Of(int id) {
        var process = OpenProcess(0x1000, false, id); IntPtr token; int length; if (process == IntPtr.Zero || !OpenProcessToken(process, 8, out token)) return "?";
        var buffer = Marshal.AllocHGlobal(256); var ok = GetTokenInformation(token, 25, buffer, 256, out length);
        var level = ok ? Marshal.ReadInt32(GetSidSubAuthority(Marshal.ReadIntPtr(buffer), 0)).ToString("x") : "?"; CloseHandle(token); CloseHandle(process); return level;
    }
}
'@ -ErrorAction SilentlyContinue
$file = 'C:\trial\before.txt'
$before = if (Test-Path $file) { Get-Content $file } else { @() }
Get-CimInstance Win32_Process | Where-Object { "$($_.ProcessId)" -notin $before -and $_.SessionId -gt 0 } | ForEach-Object {
    $owner = Invoke-CimMethod -InputObject $_ -MethodName GetOwner
    "$($_.Name) ($($_.ProcessId), started by $($_.ParentProcessId)), user $($owner.User), level $([Level]::Of($_.ProcessId)): $($_.CommandLine)"
}
(Get-CimInstance Win32_Process).ProcessId | Set-Content $file
"""
t.run("Remove-Item C:\\trial\\before.txt -ErrorAction SilentlyContinue", 30, quiet=True)
t.run(PROCESSES, 60, quiet=True)
t.as_person("on")
time.sleep(3)
t.run(PROCESSES, 60)
dialog = t.find("", {"Dialog"}, 10, SIGN_IN)
print(dialog)
left, bottom = dialog.x - dialog.width // 2, dialog.y + dialog.height // 2
t.click(left + 66, bottom - 106)
time.sleep(2)
t.picture("a-choices")
dialog = t.find("", {"Dialog"}, 10, SIGN_IN)
bottom = dialog.y + dialog.height // 2
t.point(dialog.x, dialog.y)
t.scroll(10)
time.sleep(1)
t.picture("b-scrolled")
t.click(dialog.x - 100, bottom - 81 - 42)
time.sleep(2)
t.picture("c-pin")
dialog = t.find("", {"Dialog"}, 10, SIGN_IN)
print(dialog)
t.click(dialog.x - dialog.width // 2 + 72, 576)
time.sleep(5)
t.picture("d-forgot")
print("\n==== started by the click")
t.run(PROCESSES, 60)
time.sleep(5)
t.picture("e-later")
t.run(PROCESSES, 60)
t.look()
t.describe()
t.key("esc")
time.sleep(1)
t.key("esc")
print("THE END")
