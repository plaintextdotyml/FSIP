# Shared helpers of the FSIP PowerShell scripts (load with `. lib.ps1`).
# Runs with Windows PowerShell 5.1 and PowerShell 7.

$script:RustMin = [version]'1.85.0'

function Write-Step([string]$Text) { Write-Host ''; Write-Host "== $Text" -ForegroundColor White }
function Write-Ok([string]$Text) { Write-Host "  [ok] $Text" -ForegroundColor Green }
function Write-Note([string]$Text) { Write-Host "  [!]  $Text" -ForegroundColor Yellow }
function Write-Err([string]$Text) { Write-Host "  [x]  $Text" -ForegroundColor Red }
function Stop-Fsip([string]$Text) { Write-Err $Text; exit 1 }

function Test-IsWindows {
    if ($PSVersionTable.PSVersion.Major -ge 6) { return [bool]$IsWindows }
    return $true
}

function Test-Command([string]$Name) {
    return [bool](Get-Command $Name -ErrorAction SilentlyContinue)
}

# FSIP_JA is the former name of FSIP_YES and still accepted.
if ($env:FSIP_JA -eq '1') { $env:FSIP_YES = '1' }

function Confirm-Fsip([string]$Question, [switch]$Yes) {
    if ($Yes -or $env:FSIP_YES -eq '1') { return $true }
    if (-not [Environment]::UserInteractive) {
        Write-Note "$Question - no input possible, skipped (use -Yes to confirm automatically)"
        return $false
    }
    $answer = Read-Host "  ? $Question [y/N]"
    return $answer -match '^[yYjJ]$'
}

# Reload PATH from the registry after installations.
function Update-FsipPath {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $env:Path = "$machine;$user;$env:USERPROFILE\.cargo\bin"
}

function Get-VersionFromText([string]$Text) {
    if ($Text -match '(\d+)\.(\d+)\.(\d+)') { return [version]"$($Matches[1]).$($Matches[2]).$($Matches[3])" }
    return $null
}

function Test-Rust {
    if (-not ((Test-Command 'cargo') -and (Test-Command 'rustc'))) { Write-Err 'Rust (cargo/rustc) is missing'; return $false }
    $v = Get-VersionFromText (& rustc --version)
    if ($null -eq $v -or $v -lt $script:RustMin) { Write-Err "Rust $v is too old (at least $script:RustMin)"; return $false }
    $host_ = (& rustc -vV | Select-String '^host:').ToString()
    if ($host_ -notmatch 'msvc') { Write-Note "Rust host is not MSVC ($host_) - Tauri needs stable-msvc" }
    Write-Ok "Rust $v"
    return $true
}

function Test-TauriCli {
    $out = & cargo tauri --version 2>$null
    if ($LASTEXITCODE -ne 0 -or -not $out) { Write-Err 'Tauri CLI is missing (cargo tauri)'; return $false }
    $v = Get-VersionFromText $out
    if ($null -eq $v -or $v.Major -ne 2) { Write-Err "Tauri CLI $v does not fit (version 2 required)"; return $false }
    Write-Ok "Tauri CLI $v"
    return $true
}

function Test-Msvc {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $false }
    $path = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    return -not [string]::IsNullOrWhiteSpace($path)
}

function Test-WebView2 {
    $id = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    $locations = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$id",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$id",
        "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$id"
    )
    foreach ($o in $locations) {
        $pv = (Get-ItemProperty -Path $o -Name pv -ErrorAction SilentlyContinue).pv
        if ($pv -and $pv -ne '0.0.0.0') { return $true }
    }
    return $false
}

# Write UTF-8 without BOM (Set-Content -Encoding UTF8 writes a BOM under PowerShell 5.1,
# which JSON and TOML readers reject).
function Write-Utf8([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, $Text, (New-Object Text.UTF8Encoding $false))
}

function Get-RepoRoot { return (Resolve-Path (Join-Path $PSScriptRoot '..')).Path }

# Runs a program and stops on failure.
function Invoke-Fsip([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { Stop-Fsip "$Program $($Arguments -join ' ') failed ($LASTEXITCODE)" }
}
