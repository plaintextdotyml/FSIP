<#
.SYNOPSIS
  Checks and (after asking) installs everything needed to build FSIP on Windows.

.DESCRIPTION
  Rust stable (rustup, MSVC toolchain), Visual Studio Build Tools with C++ (MSVC),
  Microsoft Edge WebView2 Runtime (via winget) and the Tauri CLI (via cargo).

  .\scripts\setup-windows.ps1          check and install missing parts after asking
  .\scripts\setup-windows.ps1 -Check   check only, install nothing (exit 1 if something is missing)
  .\scripts\setup-windows.ps1 -Yes     install without asking
#>
[CmdletBinding()]
param(
    [Alias('Pruefen')][switch]$Check,
    [Alias('Ja')][switch]$Yes
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'lib.ps1')

if (-not (Test-IsWindows)) { Stop-Fsip 'This script is for Windows (Linux: setup-linux.sh, macOS: setup-macos.sh)' }

$script:Missing = $false

function Install-Winget([string]$Id, [string]$Description, [string[]]$Extra = @()) {
    if (-not (Test-Command 'winget')) {
        Write-Err "winget is missing - please install $Description by hand (App Installer from the Microsoft Store)."
        return $false
    }
    if (-not (Confirm-Fsip "Install $Description with winget ($Id)?" -Yes:$Yes)) { return $false }
    $arguments = @('install', '--id', $Id, '-e', '--accept-source-agreements', '--accept-package-agreements') + $Extra
    & winget @arguments
    if ($LASTEXITCODE -ne 0) {
        Write-Err "winget reports error $LASTEXITCODE for $Id"
        return $false
    }
    Update-FsipPath
    return $true
}

Write-Step 'Visual Studio Build Tools (MSVC, C++)'
if (Test-Msvc) {
    Write-Ok 'MSVC tools found'
} elseif ($Check) {
    Write-Err 'MSVC tools are missing'; $script:Missing = $true
} else {
    $override = '--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
    if (-not (Install-Winget 'Microsoft.VisualStudio.2022.BuildTools' 'Visual Studio 2022 Build Tools with C++' @('--override', $override))) {
        $script:Missing = $true
    } elseif (-not (Test-Msvc)) {
        Write-Note 'Build Tools installed - you may need to sign out and in again, then run this script again.'
        $script:Missing = $true
    }
}

Write-Step 'Microsoft Edge WebView2 Runtime'
if (Test-WebView2) {
    Write-Ok 'WebView2 found'
} elseif ($Check) {
    Write-Err 'WebView2 is missing'; $script:Missing = $true
} elseif (-not (Install-Winget 'Microsoft.EdgeWebView2Runtime' 'WebView2 Runtime')) {
    $script:Missing = $true
}

Write-Step "Rust (stable, MSVC, at least $RustMin)"
if (-not (Test-Rust)) {
    if ($Check) {
        $script:Missing = $true
    } elseif (Install-Winget 'Rustlang.Rustup' 'rustup (Rust installer)') {
        if (Test-Command 'rustup') {
            & rustup toolchain install stable-msvc --profile minimal
            & rustup default stable-msvc
        }
        if (-not (Test-Rust)) { $script:Missing = $true }
    } else {
        $script:Missing = $true
    }
} elseif ((Test-Command 'rustup') -and -not $Check) {
    if (Confirm-Fsip 'Update Rust stable (rustup update stable)?' -Yes:$Yes) { & rustup update stable }
}

Write-Step 'Tauri CLI (cargo tauri, version 2)'
if (-not (Test-TauriCli)) {
    if ($Check) {
        $script:Missing = $true
    } elseif ((Test-Command 'cargo') -and (Confirm-Fsip 'Install the Tauri CLI with cargo (takes a few minutes)?' -Yes:$Yes)) {
        & cargo install tauri-cli --version '^2' --locked
        if (-not (Test-TauriCli)) { $script:Missing = $true }
    } else {
        Write-Note 'After Rust: cargo install tauri-cli --version "^2" --locked'
        $script:Missing = $true
    }
}

Write-Host ''
if ($script:Missing) {
    Write-Err 'Something is still missing (see above).'
    exit 1
}
Write-Ok 'All set. Next: .\scripts\build.ps1'
