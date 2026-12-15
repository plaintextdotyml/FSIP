<#
.SYNOPSIS
  Builds FSIP on Windows: workspace, tests, the Tauri client and FSIP Studio as installers (MSI and NSIS).

.DESCRIPTION
  .\scripts\build.ps1                      everything (release), tests, msi + nsis installers
  .\scripts\build.ps1 -SkipTests           skip the tests
  .\scripts\build.ps1 -SkipClient          without the Tauri client
  .\scripts\build.ps1 -SkipStudio          without FSIP Studio
  .\scripts\build.ps1 -Bundles nsis        only these installers (comma-separated: msi,nsis)
  .\scripts\build.ps1 -DebugBuild          debug instead of release (client without installer)

  Environment: FSIP_JOBS (parallel jobs), CARGO_TARGET_DIR (default: target\).
  The German parameter names (-OhneTests, -OhneClient, -OhneStudio, -Pakete) still work.
#>
[CmdletBinding()]
param(
    [Alias('OhneTests')][switch]$SkipTests,
    [Alias('NoClient', 'OhneClient')][switch]$SkipClient,
    [Alias('NoStudio', 'OhneStudio')][switch]$SkipStudio,
    [Alias('Pakete')][string]$Bundles = 'msi,nsis',
    [switch]$DebugBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$root = Get-RepoRoot
$jobs = if ($env:FSIP_JOBS) { $env:FSIP_JOBS } else { [string][Environment]::ProcessorCount }
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'target' }
$buildProfile = if ($DebugBuild) { 'debug' } else { 'release' }

Write-Step 'Prerequisites'
if (-not (Test-Rust)) { Stop-Fsip 'Rust is missing - run .\scripts\setup-windows.ps1 first' }
if (-not ($SkipClient -and $SkipStudio) -and -not (Test-TauriCli)) { Stop-Fsip 'Tauri CLI is missing - run .\scripts\setup-windows.ps1 first (or use -SkipClient -SkipStudio)' }
Write-Ok "Jobs: $jobs, profile: $buildProfile, target dir: $env:CARGO_TARGET_DIR"

Write-Step 'Building the workspace (fsip, fsip-serverd, fsip-helper, libraries)'
$buildArgs = @('build', '--manifest-path', (Join-Path $root 'Cargo.toml'), '--workspace', '-j', $jobs)
if (-not $DebugBuild) { $buildArgs += '--release' }
Invoke-Fsip 'cargo' $buildArgs
$bin = Join-Path $env:CARGO_TARGET_DIR $buildProfile
foreach ($b in @('fsip', 'fsip-serverd', 'fsip-helper')) {
    $exe = Join-Path $bin "$b.exe"
    if (Test-Path $exe) { Write-Ok $exe } else { Stop-Fsip "$b was not built" }
}

if (-not $SkipTests) {
    Write-Step 'Tests (cargo test --workspace)'
    Invoke-Fsip 'cargo' @('test', '--manifest-path', (Join-Path $root 'Cargo.toml'), '--workspace', '--no-fail-fast', '-j', $jobs)
    Write-Ok 'All tests passed'
}

if (-not $SkipClient) {
    # The UI (apps\client\ui) is plain HTML/CSS/JavaScript - no build step.
    Push-Location (Join-Path $root 'apps\client')
    try {
        if ($DebugBuild) {
            Write-Step 'Tauri client (debug, no installer)'
            Invoke-Fsip 'cargo' @('build', '--manifest-path', 'src-tauri\Cargo.toml', '-j', $jobs)
            Write-Ok (Join-Path $env:CARGO_TARGET_DIR 'debug\fsip-client.exe')
        } else {
            Write-Step "Bundling the Tauri client ($Bundles)"
            $env:CARGO_BUILD_JOBS = $jobs
            Invoke-Fsip 'cargo' @('tauri', 'build', '--bundles', $Bundles)
            # Admin helper next to the program (started through UAC, see docs/fsip-client.md).
            Write-Note "fsip-helper.exe from $bin belongs next to fsip-client.exe"
            $bundle = Join-Path $env:CARGO_TARGET_DIR 'release\bundle'
            Write-Step 'Results'
            Get-ChildItem -Path $bundle -Recurse -Include '*.msi', '*.exe' -ErrorAction SilentlyContinue |
                ForEach-Object { Write-Ok $_.FullName }
        }
    } finally {
        Pop-Location
    }
}

if (-not $SkipStudio) {
    # FSIP Studio (apps\studio): its own Cargo workspace; UI without a build step.
    Push-Location (Join-Path $root 'apps\studio')
    try {
        if ($DebugBuild) {
            Write-Step 'FSIP Studio (debug, no installer)'
            Invoke-Fsip 'cargo' @('build', '--manifest-path', 'src-tauri\Cargo.toml', '-j', $jobs)
            Write-Ok (Join-Path $env:CARGO_TARGET_DIR 'debug\fsip-studio.exe')
        } else {
            # Server programs for "Set up a server" (Linux) need the Rust target
            # x86_64-unknown-linux-musl and cargo-zigbuild; without them the Windows installer
            # ships none (the wizard says so).
            $musl = (& rustup target list --installed 2>$null) -contains 'x86_64-unknown-linux-musl'
            if ($musl -and (Get-Command cargo-zigbuild -ErrorAction SilentlyContinue)) {
                $out = Join-Path $root 'apps\studio\src-tauri\server-bundle'
                Invoke-Fsip 'cargo' @('zigbuild', '--manifest-path', (Join-Path $root 'Cargo.toml'), '--release', '-p', 'fsip-serverd', '--target', 'x86_64-unknown-linux-musl', '-j', $jobs)
                $serverBin = Join-Path $env:CARGO_TARGET_DIR 'x86_64-unknown-linux-musl\release\fsip-serverd'
                Copy-Item $serverBin (Join-Path $out 'fsip-serverd-x86_64-linux-musl') -Force
                $sha = (Get-FileHash -Algorithm SHA256 (Join-Path $out 'fsip-serverd-x86_64-linux-musl')).Hash.ToLower()
                $size = (Get-Item (Join-Path $out 'fsip-serverd-x86_64-linux-musl')).Length
                $ver = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
                Write-Utf8 (Join-Path $out 'manifest.json') ('{"artifacts":[{"arch":"x86_64","libc":"musl","glibc_min":null,"version":"' + $ver + '","sha256":"' + $sha + '","file":"fsip-serverd-x86_64-linux-musl","size":' + $size + '}]}')
                Write-Ok 'Server program x86_64 (musl) added to the bundle'
            } else {
                Write-Note 'Without x86_64-unknown-linux-musl and cargo-zigbuild the installer contains no server programs for "Set up a server"'
            }
            Write-Step "Bundling FSIP Studio ($Bundles)"
            $env:CARGO_BUILD_JOBS = $jobs
            Invoke-Fsip 'cargo' @('tauri', 'build', '--bundles', $Bundles)
            $bundle = Join-Path $env:CARGO_TARGET_DIR 'release\bundle'
            Get-ChildItem -Path $bundle -Recurse -Include '*Studio*.msi', '*Studio*.exe' -ErrorAction SilentlyContinue |
                ForEach-Object { Write-Ok $_.FullName }
        }
    } finally {
        Pop-Location
    }
}

Write-Step 'Done'
Write-Ok "Programs: $bin\fsip.exe, $bin\fsip-serverd.exe"
Write-Ok 'Start the demo: .\scripts\demo.ps1'
