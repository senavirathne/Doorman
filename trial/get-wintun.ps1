# get-wintun.ps1 <amd64|arm64>: puts Wintun next to the trial, if it is the file that was checked.
param([Parameter(Mandatory)][string]$kind)
$ErrorActionPreference = 'Stop'

$version = '0.14.1'
$known = @{
    amd64 = 'E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE'
    arm64 = 'F7BA89005544BE9D85231A9E0D5F23B2D15B3311667E2DAD0DEBD344918A3F80'
}
$folder = Join-Path ([IO.Path]::GetTempPath()) 'wintun'
Invoke-WebRequest "https://www.wintun.net/builds/wintun-$version.zip" -OutFile "$folder.zip"
Expand-Archive "$folder.zip" $folder -Force
$library = "$folder/wintun/bin/$kind/wintun.dll"
$hash = (Get-FileHash $library).Hash
if ($hash -ne $known[$kind]) { throw "This isn't the known Wintun $version`: $hash" }
$signature = Get-AuthenticodeSignature $library
"Wintun $version, $($signature.Status), signed by $($signature.SignerCertificate.Subject)"
Copy-Item $library "$PSScriptRoot/target/release/"
