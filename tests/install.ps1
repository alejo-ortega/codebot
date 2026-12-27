# Runs docs/public/install.ps1 against locally built packages.
param([Parameter(Mandatory)][string]$Packages)
$ErrorActionPreference = 'Stop'
$global:packages = (Resolve-Path $Packages).Path
$installer = Get-Content "$PSScriptRoot\..\docs\public\install.ps1" -Raw
$work = Join-Path ([IO.Path]::GetTempPath()) "cb-$([Guid]::NewGuid().ToString('N').Substring(0, 8))"
New-Item -ItemType Directory $work | Out-Null
$env:USERPROFILE = $work
$exe = "$work\.local\bin\codebot.exe"
$global:corrupt = $true
# Functions take precedence over cmdlets, so this replaces the download.
function global:Invoke-WebRequest([switch]$UseBasicParsing, [string]$Uri, [string]$OutFile) {
    Copy-Item (Join-Path $global:packages ($Uri -split '/')[-1]) $OutFile
    if ($global:corrupt -and $OutFile -like '*.zip') { Add-Content $OutFile 'x' }
}
function Invoke-Codebot {
    # Capturing output also proves the server does not hold the pipe open.
    $out = & $exe @args
    if ($LASTEXITCODE -ne 0) { throw "codebot $args failed: $out" }
    Write-Host "codebot ${args}: $out"
}

$rejected = $false
try { Invoke-Expression $installer } catch { $rejected = "$_" -like '*Checksum mismatch*' }
if (-not $rejected -or (Test-Path $exe)) { throw 'Accepted a corrupt archive' }
$global:corrupt = $false
Invoke-Expression $installer
try {
    Invoke-Codebot start
    Invoke-Expression $installer # replace the binary while its server runs
    Invoke-Codebot status
    Invoke-Codebot stop
    Invoke-Codebot start
}
finally { & $exe stop }
Write-Host 'Installer tests passed'
