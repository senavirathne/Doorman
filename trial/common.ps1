# What the tests share.
$ErrorActionPreference = 'Stop'
$trial = "$PSScriptRoot/target/release/doorman-trial.exe"
$out = Join-Path ([IO.Path]::GetTempPath()) 'trial'
New-Item $out -ItemType Directory -Force | Out-Null
$curl = "$env:SystemRoot\System32\curl.exe"
# Only the test network passes Doorman, so that the connection to GitHub stays out of it.
$scope = '198.18.0.0/16', '198.19.0.0/16', '2001:db8::/33', '2001:db8:8000::/33' | ForEach-Object { '--only', $_ }
$script:failed = 0

function Check([string]$what, [scriptblock]$test) {
    $isRight = try { [bool](& $test) } catch { Write-Host "        $_"; $false }
    Write-Host "$(if ($isRight) { 'ok    ' } else { 'FAILED' })  $what"
    if (-not $isRight) { $script:failed++ }
}

function Wait-Until([double]$seconds, [scriptblock]$test) {
    $end = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -gt $end) { return $false }
        Start-Sleep -Milliseconds 20
    }
    $true
}

# Starts the trial in the background, and waits until it is ready.
function Start-Trial([string]$name, [string[]]$words) {
    $words = $words | ForEach-Object { if ($_ -match ' ') { "`"$_`"" } else { $_ } }
    $process = Start-Process $trial $words -RedirectStandardOutput "$out/$name.txt" -RedirectStandardError "$out/$name-errors.txt" -PassThru -NoNewWindow
    $null = $process.Handle # so that its exit code stays known
    if (-not (Wait-Until 30 { $process.HasExited -or (Select-String -Quiet '^ready' "$out/$name.txt") }) -or $process.HasExited) {
        Get-Content "$out/$name.txt", "$out/$name-errors.txt" | Write-Host
        throw "$name isn't ready"
    }
    $process
}

function Stop-Doorman($process, [int]$seconds = 5) {
    & $trial stop
    if (-not $process.WaitForExit($seconds * 1000)) { throw "Doorman doesn't end" }
}

# Asks a server of the test network for its page. The name decides which site that is.
function Get-Site([string]$name, [string]$address = '198.18.0.10', [string]$program = $curl) {
    & $program --silent --show-error --max-time 5 --resolve "${name}:80:$address" "http://$name/" 2>&1
}

function Get-Log { Get-Content "$out/doorman.txt" }
