# download.ps1 <rounds>: what a real download of a gigabyte costs the processor: without Doorman, and with several sizes of the
# packets between apps and Doorman.
param([int]$rounds = 5)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Look -Name Times -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool GetSystemTimes(out long idle, out long kernel, out long user);'
function Get-Busy {
    $idle, $kernel, $user = 0L, 0L, 0L
    [void][Look.Times]::GetSystemTimes([ref]$idle, [ref]$kernel, [ref]$user)
    ($kernel + $user - $idle) / 1e7 # in seconds of one core
}
$url = 'https://github.com/godotengine/godot/releases/download/4.3-stable/Godot_v4.3-stable_export_templates.tpz'
Set-Content C:\look\doorman.rules 'allow * *'
$variants = 'without', '9000', '16000', '32000', '65535'
foreach ($round in 1..$rounds) {
    foreach ($number in 0..4) {
        $variant = $variants[($number + $round) % 5]
        if ($variant -ne 'without') {
            New-Service Doorman -BinaryPathName "C:\look\$variant\doorman.exe --rules C:\look\doorman.rules run" -StartupType Manual | Out-Null
            & "C:\look\$variant\doorman.exe" start
            Start-Sleep 2
            $process = Get-Process -Id (Get-CimInstance Win32_Service -Filter "Name = 'Doorman'").ProcessId
            $own = $process.TotalProcessorTime.TotalSeconds
        }
        $before, $start = (Get-Busy), (Get-Date)
        $bytes = [double](curl.exe --silent --location --max-time 120 --output NUL --write-out '%{size_download}' $url)
        $time, $busy = ((Get-Date) - $start).TotalSeconds, ((Get-Busy) - $before)
        $gigabytes = $bytes / 1e9
        $line = '{0,-8} {1:0.00} GB at {2,5:0} Mbit/s: {3:0.0} s of a core for each GB, {4:0} % of the processor' -f $variant, $gigabytes, ($bytes * 8e-6 / $time), ($busy / $gigabytes), ($busy / $time / $env:NUMBER_OF_PROCESSORS * 100)
        if ($variant -ne 'without') {
            $process.Refresh()
            $line += ', Doorman itself {0:0.0} s' -f (($process.TotalProcessorTime.TotalSeconds - $own) / $gigabytes)
            & "C:\look\$variant\doorman.exe" quit
            Remove-Service Doorman
        }
        $line
        Start-Sleep 1
    }
}
