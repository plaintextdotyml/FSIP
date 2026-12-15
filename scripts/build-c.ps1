<#
.SYNOPSIS
  Builds libfsip (C ABI) on Windows and installs the header, libraries, pkg-config file and CMake package.

.DESCRIPTION
  .\scripts\build-c.ps1                          build release, install into target\fsip-c
  .\scripts\build-c.ps1 -Prefix C:\fsip          other destination
  .\scripts\build-c.ps1 -DebugBuild              debug instead of release
  .\scripts\build-c.ps1 -Check                   afterwards build and run the C examples through CMake

  Result under Prefix:
    include\fsip.h
    lib\fsip.lib (static), lib\fsip.dll.lib (import library), bin\fsip.dll
    lib\pkgconfig\fsip.pc, lib\cmake\fsip\fsipConfig.cmake, fsipConfigVersion.cmake

  Environment: FSIP_JOBS (parallel jobs, default 2), CARGO_TARGET_DIR (default: target\).
  The German parameter name -Pruefen still works.
#>
[CmdletBinding()]
param(
    [string]$Prefix = '',
    [switch]$DebugBuild,
    [Alias('Pruefen')][switch]$Check
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$root = Get-RepoRoot
$jobs = if ($env:FSIP_JOBS) { $env:FSIP_JOBS } else { '2' }
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'target' }
if (-not $Prefix) { $Prefix = Join-Path $root 'target\fsip-c' }
$buildProfile = if ($DebugBuild) { 'debug' } else { 'release' }
$ffi = Join-Path $root 'crates\fsip-ffi'
# System libraries that a statically linked Rust library needs with MSVC.
$native = @('ws2_32', 'userenv', 'bcrypt', 'ntdll', 'advapi32', 'kernel32', 'synchronization', 'ole32', 'crypt32', 'secur32')

Write-Step "Building libfsip ($buildProfile)"
if (-not (Test-Command 'cargo')) { Stop-Fsip 'cargo is missing (scripts\setup-windows.ps1)' }
$cargoArgs = @('build', '-p', 'fsip-ffi', '--lib', '-j', $jobs)
if ($buildProfile -eq 'release') { $cargoArgs += '--release' }
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { Stop-Fsip 'cargo build failed' }
$out = Join-Path $env:CARGO_TARGET_DIR $buildProfile
foreach ($f in @('fsip.lib', 'fsip.dll', 'fsip.dll.lib')) {
    if (-not (Test-Path (Join-Path $out $f))) { Stop-Fsip "$f is missing in $out" }
}
Write-Ok "$out\fsip.lib, fsip.dll"

Write-Step 'Checking the header'
if (Test-Command 'cbindgen') {
    $tmp = [System.IO.Path]::GetTempFileName()
    Push-Location $ffi
    try { & cbindgen --quiet --config cbindgen.toml --crate fsip-ffi --output $tmp } finally { Pop-Location }
    $generated = Get-Content -Raw $tmp
    $committed = Get-Content -Raw (Join-Path $ffi 'include\fsip.h')
    Remove-Item $tmp
    if ($generated -ne $committed) { Stop-Fsip 'include\fsip.h is out of date: run crates\fsip-ffi\gen-header.sh' }
    Write-Ok 'include\fsip.h is up to date'
} else {
    Write-Note 'cbindgen is missing - using the committed header (cargo install cbindgen)'
}

$header = Get-Content (Join-Path $ffi 'include\fsip.h')
$abiLine = $header | Where-Object { $_ -match '^#define FSIP_ABI_VERSION (\d+)$' } | Select-Object -First 1
if (-not $abiLine) { Stop-Fsip 'FSIP_ABI_VERSION not found in the header' }
$abi = [int]($abiLine -replace '^#define FSIP_ABI_VERSION ', '')
$abiMajor = [math]::Floor($abi / 10000)
$abiVersion = "$abiMajor.$([math]::Floor($abi / 100) % 100).$($abi % 100)"
$libLine = Get-Content (Join-Path $root 'Cargo.toml') | Where-Object { $_ -match '^version = "(.*)"$' } | Select-Object -First 1
$libVersion = $libLine -replace '^version = "(.*)"$', '$1'

Write-Step "Installing into $Prefix"
foreach ($d in @('include', 'bin', 'lib\pkgconfig', 'lib\cmake\fsip')) {
    New-Item -ItemType Directory -Force -Path (Join-Path $Prefix $d) | Out-Null
}
Copy-Item (Join-Path $ffi 'include\fsip.h') (Join-Path $Prefix 'include\fsip.h') -Force
Copy-Item (Join-Path $out 'fsip.lib') (Join-Path $Prefix 'lib\fsip.lib') -Force
Copy-Item (Join-Path $out 'fsip.dll.lib') (Join-Path $Prefix 'lib\fsip.dll.lib') -Force
Copy-Item (Join-Path $out 'fsip.dll') (Join-Path $Prefix 'bin\fsip.dll') -Force

$prefixSlash = $Prefix -replace '\\', '/'
function Set-Template([string]$Source, [string]$Target) {
    $t = Get-Content -Raw (Join-Path $ffi $Source)
    $t = $t.Replace('@PREFIX@', $prefixSlash).Replace('@ABI_VERSION@', $abiVersion).Replace('@ABI_MAJOR@', [string]$abiMajor)
    $t = $t.Replace('@LIB_VERSION@', $libVersion).Replace('@NATIVE_LIBS@', (($native | ForEach-Object { "-l$_" }) -join ' '))
    $t = $t.Replace('@NATIVE_CMAKE@', ($native -join ';')).Replace('@STATIC_NAME@', 'fsip.lib')
    $t = $t.Replace('@SHARED_DIR@', 'bin').Replace('@SHARED_NAME@', 'fsip.dll').Replace('@IMPLIB_NAME@', 'fsip.dll.lib')
    Write-Utf8 (Join-Path $Prefix $Target) $t
}
Set-Template 'pkg\fsip.pc.in' 'lib\pkgconfig\fsip.pc'
Set-Template 'pkg\fsipConfig.cmake.in' 'lib\cmake\fsip\fsipConfig.cmake'
Set-Template 'pkg\fsipConfigVersion.cmake.in' 'lib\cmake\fsip\fsipConfigVersion.cmake'
Write-Ok "ABI $abiVersion, library $libVersion"

if ($Check) {
    Write-Step 'Building the examples through CMake (find_package(fsip), static)'
    if (-not (Test-Command 'cmake')) { Stop-Fsip 'cmake is missing' }
    $work = Join-Path ([System.IO.Path]::GetTempPath()) ("fsip-c-" + [guid]::NewGuid())
    try {
        & cmake -S (Join-Path $root 'examples\c') -B $work "-DCMAKE_PREFIX_PATH=$Prefix" -DFSIP_USE_STATIC=ON | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Fsip 'cmake failed' }
        & cmake --build $work --config Release | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Fsip 'Building the examples failed' }
        $bin = if (Test-Path (Join-Path $work 'Release')) { Join-Path $work 'Release' } else { $work }
        & (Join-Path $bin 'publish_minimal.exe') (Join-Path $work 'store') | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Fsip 'publish_minimal failed' }
        & (Join-Path $bin 'verify_store.exe') (Join-Path $work 'store') | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Fsip 'verify_store failed' }
        & (Join-Path $bin 'dpop_roundtrip.exe') | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Fsip 'dpop_roundtrip failed' }
        Write-Ok 'publish, offline verification, DPoP'
    } finally {
        Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
    }
}

Write-Step 'Done'
Write-Ok "Header:      $Prefix\include\fsip.h"
Write-Ok "Library:     $Prefix\lib\fsip.lib (static), $Prefix\bin\fsip.dll (+ lib\fsip.dll.lib)"
Write-Ok "CMake:       -DCMAKE_PREFIX_PATH=$Prefix, find_package(fsip 1 CONFIG REQUIRED)"
