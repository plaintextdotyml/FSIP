<#
.SYNOPSIS
  Live update for the demo: publishes a new version of hello-fsip into the folder
  that the running fsip-serverd serves (started with .\scripts\demo.ps1 or
  scripts/demo.sh).

.DESCRIPTION
  .\scripts\demo-update.ps1                    next version (1.2.0, then 1.3.0, ...)
  .\scripts\demo-update.ps1 -Version 1.3.0     another version (must be newer)
  .\scripts\demo-update.ps1 -Dir DIR           working folder of the demo (default: ~\.fsip-demo)
  .\scripts\demo-update.ps1 -Port 8090         port of the running server (default 8080)

  Exactly one file changes per platform. The client reports the update and downloads
  only the new chunks. In the client: Library -> "..." next to hello-fsip ->
  "Check for updates", then "Install update". The German parameter name -Ordner
  still works.
#>
[CmdletBinding()]
param(
    [ValidatePattern('^(\d+\.\d+\.\d+)?$')][string]$Version = '',
    [ValidateRange(1, 65535)][int]$Port = 8080,
    [Alias('Ordner')][string]$Dir = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$root = Get-RepoRoot
$jobs = if ($env:FSIP_JOBS) { $env:FSIP_JOBS } else { [string][Environment]::ProcessorCount }
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'target' }
$work = if ($Dir) { $Dir } else { Join-Path $HOME '.fsip-demo' }
$base = "http://127.0.0.1:$Port"
if (-not $env:FSIP_PASSPHRASE) { $env:FSIP_PASSPHRASE = 'demo-only-for-tests' }
$item = 'org.example.hello-fsip'
$content = Join-Path (Join-Path (Join-Path (Join-Path $root 'examples') 'demo-store') 'content') 'hello-fsip'

Write-Step 'Finding the running demo'
# demo.sh puts the store under store\, demo.ps1 directly into the working folder.
$storeDir = if (Test-Path (Join-Path (Join-Path $work 'store') 'project')) { Join-Path $work 'store' } else { $work }
$proj = Join-Path $storeDir 'project'
$out = Join-Path $storeDir 'www'
if (-not (Test-Path $proj) -or -not (Test-Path $out)) { Stop-Fsip "No demo store in $work - run .\scripts\demo.ps1 first" }
$running = $false
try {
    Invoke-WebRequest -UseBasicParsing -Uri "$base/.well-known/fsip.json" -TimeoutSec 3 | Out-Null
    $running = $true
    Write-Ok "fsip-serverd answers on $base"
} catch {
    Write-Note "No server on $base - publishing into $out anyway"
}

$exe = if (Test-IsWindows) { 'fsip.exe' } else { 'fsip' }
$fsipExe = if ($env:FSIP_BIN) { $env:FSIP_BIN } else { Join-Path (Join-Path $env:CARGO_TARGET_DIR 'debug') $exe }
if (-not (Test-Path $fsipExe)) {
    Write-Step 'Building fsip'
    Invoke-Fsip 'cargo' @('build', '--manifest-path', (Join-Path $root 'Cargo.toml'), '-j', $jobs, '-p', 'fsip-cli', '--bin', 'fsip')
}
function Invoke-FsipCli([string[]]$Arguments) { Invoke-Fsip $fsipExe (@('--no-prompt') + $Arguments) }

if (-not $Version) {
    # Next minor version after the highest version built so far (build-x.y.z).
    $latest = Get-ChildItem -Path $storeDir -Directory -Filter 'build-*' -ErrorAction SilentlyContinue |
        ForEach-Object { [version]($_.Name.Substring(6)) } | Sort-Object | Select-Object -Last 1
    if (-not $latest) { $latest = [version]'1.1.0' }
    $Version = "$($latest.Major).$($latest.Minor + 1).0"
}

Write-Step "Preparing hello-fsip $Version (one changed file per platform)"
$build = Join-Path $storeDir "build-$Version"
if (Test-Path $build) { Remove-Item -Recurse -Force $build }
$previous = Get-ChildItem -Directory -Path $storeDir -Filter 'build-*' |
    Where-Object { $_.Name -ne "build-$Version" } |
    Sort-Object { [version]($_.Name.Substring(6)) } | Select-Object -Last 1
$source = if ($previous) { $previous.FullName } else { $content }
New-Item -ItemType Directory -Force -Path $build | Out-Null
Copy-Item -Recurse -Path (Join-Path $source '*') -Destination $build
Write-Ok "Starting point: $source"

$utf8 = New-Object System.Text.UTF8Encoding($false)
function Update-Script([string]$Path, [string]$Pattern, [string]$Replacement, [string]$NewLine, [string]$LineEnd) {
    $text = [IO.File]::ReadAllText($Path, $utf8)
    $text = [regex]::Replace($text, $Pattern, $Replacement, 'Multiline')
    if (-not $text.EndsWith($LineEnd)) { $text += $LineEnd }
    [IO.File]::WriteAllText($Path, $text + $NewLine + $LineEnd, $utf8)
}
foreach ($os in @('linux', 'macos')) {
    Update-Script (Join-Path (Join-Path $build $os) 'hello-fsip.sh') '^echo "Version: [^"]*"$' "echo `"Version: $Version`"" `
        "echo `"New in ${Version}: live update from scripts/demo-update.ps1`"" "`n"
}
Update-Script (Join-Path (Join-Path $build 'windows') 'hello-fsip.cmd') '^echo Version: [^\r\n]*' "echo Version: $Version" `
    "echo New in ${Version}: live update from scripts/demo-update.ps1" "`r`n"
$changelog = Join-Path $content "changelog-$Version.md"
if (-not (Test-Path $changelog)) {
    $changelog = Join-Path $build "changelog-$Version.md"
    [IO.File]::WriteAllText($changelog, "## $Version`n`n- Live update of the demo`n", $utf8)
}
Write-Ok 'Changes: linux\hello-fsip.sh, macos\hello-fsip.sh, windows\hello-fsip.cmd'

Write-Step "Signing release $Version"
$targets = @(
    @{ os = 'linux'; arch = 'x64'; exe = 'hello-fsip.sh' },
    @{ os = 'windows'; arch = 'x64'; exe = 'hello-fsip.cmd' },
    @{ os = 'macos'; arch = 'universal'; exe = 'hello-fsip.sh' }
)
foreach ($z in $targets) {
    Invoke-FsipCli @('-C', $proj, 'release', '--item', $item, '--version', $Version, '--os', $z.os, '--arch', $z.arch,
        (Join-Path $build $z.os), '--changelog', $changelog, '--launch', $z.exe, '--shortcut')
}

Write-Step "Publishing into the served folder ($out)"
Invoke-FsipCli @('publish', $proj, '--out', $out)
$serverId = ((& $fsipExe --no-prompt -C $proj keys list) | Select-String '^Server[- ]ID ').ToString().Substring(10)
$verifyTarget = if ($running) { $base } else { $out }
Invoke-FsipCli @('verify', $verifyTarget, '--server-id', $serverId)
Write-Ok 'Inspector: no errors'

Write-Host ''
Write-Host "  hello-fsip $Version is published." -ForegroundColor White
Write-Host '  In the client: Library -> "..." next to hello-fsip -> "Check for updates", then'
Write-Host "  `"Install update $Version`". Below the entry the client then shows how many"
Write-Host '  chunks were downloaded and how many were reused.'
Write-Host ''
