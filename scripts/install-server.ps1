<#
.SYNOPSIS
  Installs fsip-serverd on Windows and starts the setup wizard.

.DESCRIPTION
  Builds fsip-serverd (or uses a prebuilt program), copies it to
  "C:\Program Files\FSIP" and starts `fsip-serverd setup`. The Windows service is
  set up by `setup --install-service` (run as administrator).

.EXAMPLE
  .\scripts\install-server.ps1
  .\scripts\install-server.ps1 -Full
  .\scripts\install-server.ps1 -Binary .\fsip-serverd.exe -SetupArgs '--domain','store.example.org','--non-interactive','--install-service'
#>
[CmdletBinding()]
param(
    [string]$Binary = '',
    [string]$Prefix = (Join-Path $env:ProgramFiles 'FSIP'),
    [switch]$Full,
    [int]$Jobs = 2,
    [switch]$NoSetup,
    [string[]]$SetupArgs = @()
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')
$root = Split-Path $PSScriptRoot -Parent

if (-not (Test-IsWindows)) { Stop-Fsip 'Windows only - on Linux/macOS use scripts/install-server.sh' }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) {
    Write-Note 'Without administrator rights, installing into Program Files and the service do not work. Use "Run as administrator" for PowerShell.'
}

if (-not $Binary) {
    $feat = if ($Full) { ' (features: full)' } else { '' }
    Write-Step "Building fsip-serverd$feat"
    if (-not (Test-Command 'cargo')) { Stop-Fsip 'Rust is missing: https://rustup.rs (or scripts\setup-windows.ps1)' }
    $cargoArgs = @('build', '--release', '--locked', '-p', 'fsip-serverd', '-j', $Jobs,
        '--manifest-path', (Join-Path $root 'Cargo.toml'))
    if ($Full) { $cargoArgs += @('--features', 'full') }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { Stop-Fsip 'Build failed' }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    $Binary = Join-Path $target 'release\fsip-serverd.exe'
}
if (-not (Test-Path $Binary)) { Stop-Fsip "$Binary does not exist" }
$version = & $Binary --version
if ($LASTEXITCODE -ne 0) { Stop-Fsip "$Binary does not start" }
Write-Ok $version

Write-Step "Installing into $Prefix"
New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
$dest = Join-Path $Prefix 'fsip-serverd.exe'
Copy-Item -Force $Binary $dest
Write-Ok $dest
$machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
if ($admin -and ($machinePath -split ';') -notcontains $Prefix) {
    [Environment]::SetEnvironmentVariable('Path', "$machinePath;$Prefix", 'Machine')
    Write-Ok "$Prefix added to PATH (open a new console)"
}

if ($NoSetup) {
    Write-Note 'Set up later with: fsip-serverd setup'
    exit 0
}
Write-Step 'Setup'
& $dest setup --binary $dest @SetupArgs
exit $LASTEXITCODE
