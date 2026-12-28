# Runs as a service of Windows would: gets tasks over the serial port, which no network setting can touch, and answers there.
$port = [IO.Ports.SerialPort]::new('COM1', 115200)
$port.ReadBufferSize = 1MB
$port.WriteBufferSize = 1MB
$port.NewLine = "`n"
$port.Open()
$port.WriteLine('')
$port.WriteLine('@@ready')
$ProgressPreference = 'SilentlyContinue'
$env:NO_COLOR = '1'
while ($true) {
    $line = $port.ReadLine()
    if (-not $line.StartsWith('@@')) { continue }
    $task = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($line.Substring(2))) | ConvertFrom-Json
    Set-Content C:\trial\task.ps1 $task.script -Encoding UTF8
    $shell = 'C:\trial\powershell\pwsh.exe'
    if (-not (Test-Path $shell)) { $shell = 'powershell.exe' }
    $output = & $shell -NoProfile -ExecutionPolicy Bypass -File C:\trial\task.ps1 2>&1 | Out-String -Width 220
    $result = @{ id = $task.id; code = $LASTEXITCODE; output = $output } | ConvertTo-Json -Compress
    $port.WriteLine('@@' + [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($result)))
}
