import importlib

import tools

importlib.reload(tools)
t = tools.Tools(lab)
t.wake()
t.build()
t.install()
DOORMAN = "& 'C:\\Program Files\\Doorman\\doorman.exe'"
lab.run("Get-DnsClientServerAddress | Where-Object ServerAddresses | Format-Table InterfaceIndex, InterfaceAlias, AddressFamily, ServerAddresses", 30)
ASK = """
$servers = Get-DnsClientServerAddress | Where-Object ServerAddresses | ForEach-Object { $_.ServerAddresses } | Sort-Object -Unique
foreach ($server in $servers) {
    $result = 'no answer'
    $time = Measure-Command { try { $answer = Resolve-DnsName open.test -Server $server -DnsOnly -QuickTimeout -ErrorAction Stop; $result = ($answer.IPAddress -join ', ') } catch { $script:result = $_.Exception.Message } }
    "$server`: $result, $([int]$time.TotalMilliseconds) ms"
}
foreach ($name in 'open.test', 'wdcp.microsoft.com', 'nothing.example') {
    ipconfig.exe /flushdns | Out-Null
    $result = 'nothing'
    $time = Measure-Command { try { $result = (Resolve-DnsName $name -ErrorAction Stop).IPAddress -join ', ' } catch { $script:result = $_.Exception.Message } }
    "$name`: $result, $([int]$time.TotalMilliseconds) ms"
}
"""
for state, how in ("on", f"{DOORMAN} on"), ("off", f"{DOORMAN} off"), ("stopped", "Stop-Service Doorman"), ("on again", f"Start-Service Doorman; Start-Sleep 3; {DOORMAN} on"):
    print(f"\n==== Doorman is {state}")
    lab.run(f"{how}; Start-Sleep 6", 40, quiet=True)
    lab.run(ASK, 100)
print("THE END")
