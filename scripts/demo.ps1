<#
.SYNOPSIS
  Demo on Windows: build the example store with fsip, start fsip-serverd, start the client.

.DESCRIPTION
  .\scripts\demo.ps1                  build the store, start the server, start the client
  .\scripts\demo.ps1 -NoClient        store and server only (runs until Ctrl+C)
  .\scripts\demo.ps1 -Check           store and server, check that it answers, then quit
  .\scripts\demo.ps1 -Port 8090       other port (default 8080)
  .\scripts\demo.ps1 -Fresh           create the demo store again (new keys -> new server ID)
  .\scripts\demo.ps1 -Dir DIR         working folder (default: ~\.fsip-demo)

  For demonstrations only: demo passphrase, no TLS, no sign-in. The client is a
  debug build; only debug builds read the development policy (FSIP_DEV_POLICY) that
  allows HTTP on the local network. The German parameter names (-OhneClient,
  -NurPruefen, -Neu, -Ordner) still work.
#>
[CmdletBinding()]
param(
    [Alias('OhneClient', 'SkipClient')][switch]$NoClient,
    [Alias('NurPruefen')][switch]$Check,
    [Alias('Neu', 'New')][switch]$Fresh,
    [ValidateRange(1, 65535)][int]$Port = 8080,
    [Alias('Ordner')][string]$Dir = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib.ps1')

$root = Get-RepoRoot
$jobs = if ($env:FSIP_JOBS) { $env:FSIP_JOBS } else { [string][Environment]::ProcessorCount }
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'target' }
# The default is kept across restarts so that the server ID stays the same.
$work = if ($Dir) { $Dir } else { Join-Path $HOME '.fsip-demo' }
$base = "http://127.0.0.1:$Port"
if (-not $env:FSIP_PASSPHRASE) { $env:FSIP_PASSPHRASE = 'demo-only-for-tests' }
$content = Join-Path $root 'examples\demo-store\content'

Write-Step 'Prerequisites'
if (-not (Test-Rust)) { Stop-Fsip 'Rust is missing - run .\scripts\setup-windows.ps1 first' }
$inUse = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue
if ($inUse) { Stop-Fsip "Port $Port is in use - choose another one with -Port" }
Write-Ok "Port $Port is free, working folder $work"

Write-Step 'Building fsip and fsip-serverd'
Invoke-Fsip 'cargo' @('build', '--manifest-path', (Join-Path $root 'Cargo.toml'), '-j', $jobs, '-p', 'fsip-cli', '-p', 'fsip-serverd', '--bin', 'fsip', '--bin', 'fsip-serverd')
$bin = Join-Path $env:CARGO_TARGET_DIR 'debug'
$fsipExe = Join-Path $bin 'fsip.exe'
function Invoke-FsipCli([string[]]$Arguments) { Invoke-Fsip $fsipExe (@('--no-prompt') + $Arguments) }

$proj = Join-Path $work 'project'
$out = Join-Path $work 'www'
if (-not $Fresh -and (Test-Path (Join-Path $proj 'fsip.toml')) -and (Test-Path $out)) {
    # Reuse the existing store: same keys, same server ID, versions keep increasing.
    Write-Step "Reusing the existing demo store ($work)"
    Write-Note 'Start from scratch with -Fresh (then remove the old server entry in the client)'
} else {
    Write-Step 'Building the example store (like examples/demo-store/build.sh)'
    if (Test-Path $work) { Remove-Item -Recurse -Force $work }
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    Invoke-FsipCli @('init', $proj, '--name', 'FSIP Demo Store', '--origin', "localhost:$Port", '--origin', "127.0.0.1:$Port",
        '--publisher', 'FSIP Demo', '--fanout', '8', '--kdf-memory-kib', '8192', '--kdf-iterations', '1')
    Write-Utf8 (Join-Path $proj 'legal.json') @'
    {
      "operator": {"name": "FSIP Demo", "address": "Example Street 1, 12345 Sample Town, DE",
                   "email": "demo@example.org"},
      "country": "DE",
      "contact_points": [{"for": "users", "email": "demo@example.org", "languages": ["de"]}]
    }
    '@
    Invoke-FsipCli @('-C', $proj, 'add', '--item', 'org.example.hello-fsip', '--kind', 'app', '--name', 'hello-fsip',
        '--description', (Join-Path $content 'hello-fsip\description.md'), '--category', 'demo', '--tag', 'script',
        '--icon', (Join-Path $content 'hello-fsip\icon.png'), '--age-ratings', (Join-Path $content 'hello-fsip\age-ratings.json'))
    Invoke-FsipCli @('-C', $proj, 'add', '--item', 'org.example.handbook', '--kind', 'document', '--name', 'FSIP Handbook',
        '--description', (Join-Path $content 'handbook\description.md'), '--category', 'demo', '--tag', 'docs',
        '--icon', (Join-Path $content 'handbook\icon.png'), '--age-ratings', (Join-Path $content 'handbook\age-ratings.json'))
    $targets = @(
        @{ os = 'linux'; arch = 'x64'; exe = 'hello-fsip.sh' },
        @{ os = 'windows'; arch = 'x64'; exe = 'hello-fsip.cmd' },
        @{ os = 'macos'; arch = 'universal'; exe = 'hello-fsip.sh' }
    )
    foreach ($z in $targets) {
        Invoke-FsipCli @('-C', $proj, 'release', '--item', 'org.example.hello-fsip', '--version', '1.0.0', '--os', $z.os, '--arch', $z.arch,
            (Join-Path $content "hello-fsip\$($z.os)"), '--changelog', (Join-Path $content 'hello-fsip\changelog-1.0.0.md'),
            '--launch', $z.exe, '--shortcut')
    }
    Invoke-FsipCli @('-C', $proj, 'release', '--item', 'org.example.handbook', '--version', '1', '--os', 'any', '--arch', 'any',
        (Join-Path $content 'handbook\doc'), '--changelog', (Join-Path $content 'handbook\changelog-1.md'))
    Invoke-FsipCli @('publish', $proj, '--out', $out)
    if ($Fresh) { Write-Note "New keys: remove the old entry for $base in the client and add it again." }
}
$serverId = ((& $fsipExe --no-prompt -C $proj keys list) | Select-String '^Server[- ]ID ').ToString().Substring(10)
Write-Ok "Store: $out"
Write-Ok "Server ID: $serverId"

Write-Step 'Configuring fsip-serverd'
$srv = Join-Path $work 'server'
New-Item -ItemType Directory -Force -Path $srv | Out-Null
Invoke-FsipCli @('-C', $proj, 'keys', 'export', '--role', 'entitlements', '--plain', '--out', (Join-Path $srv 'entitlements.key'))
'{"keys": []}' | Set-Content -Encoding ASCII -Path (Join-Path $srv 'no-sign-in.jwks.json')
# TOML literal strings (single quotes): backslashes in Windows paths stay as they are.
Write-Utf8 (Join-Path $srv 'fsip-serverd.toml') @"
# Demo configuration (generated by scripts\demo.ps1) - do not use in production.
listen = "127.0.0.1:$Port"
public_url = "$base"
development_mode = true
static_dir = '$out'
entitlements_key_file = '$(Join-Path $srv 'entitlements.key')'
database = ":memory:"

[profiles]
entitlements = false
commerce = false
redeem = false
reports = false
live = true
health = true

[auth]
issuer = "http://127.0.0.1:9/no-sign-in"
discovery = false
jwks_file = '$(Join-Path $srv 'no-sign-in.jwks.json')'
"@

Write-Step 'Starting fsip-serverd'
$env:FSIP_LOG = 'warn'
$server = Start-Process -FilePath (Join-Path $bin 'fsip-serverd.exe') -ArgumentList @('--config', (Join-Path $srv 'fsip-serverd.toml')) `
    -RedirectStandardOutput (Join-Path $srv 'serverd.log') -RedirectStandardError (Join-Path $srv 'serverd.err.log') `
    -NoNewWindow -PassThru
try {
    $ready = $false
    for ($i = 0; $i -lt 60; $i++) {
        if ($server.HasExited) { Stop-Fsip "fsip-serverd crashed (see $srv\serverd.err.log)" }
        try {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/.well-known/fsip.json" -TimeoutSec 2 | Out-Null
            $ready = $true
            break
        } catch {
            Start-Sleep -Milliseconds 500
        }
    }
    if (-not $ready) { Stop-Fsip "fsip-serverd does not answer (see $srv\serverd.err.log)" }
    Write-Ok "fsip-serverd is running (PID $($server.Id)) on $base"
    Invoke-FsipCli @('verify', $base, '--server-id', $serverId)

    Write-Host ''
    Write-Host '  In the client, open "Manage stores" -> "Add store" and enter:' -ForegroundColor White
    Write-Host ''
    Write-Host "      $base"
    Write-Host ''
    Write-Host '  The server ID for comparison (shown as "unverified" until you confirm it):'
    Write-Host "      $serverId"
    Write-Host ''

    if ($Check) { Write-Ok 'Check finished.'; return }

    if (-not $NoClient) {
        Write-Step 'Starting the client (debug build with development policy)'
        $policy = Join-Path $work 'client-policy.json'
        '{"network": {"allow_http_private": true}}' | Set-Content -Encoding ASCII -Path $policy
        Push-Location (Join-Path $root 'apps\client')
        try {
            Invoke-Fsip 'cargo' @('build', '--manifest-path', 'src-tauri\Cargo.toml', '-j', $jobs)
        } finally {
            Pop-Location
        }
        Write-Ok 'Client is running - closing the window also stops the server.'
        $env:FSIP_DEV_POLICY = $policy
        & (Join-Path $env:CARGO_TARGET_DIR 'debug\fsip-client.exe')
    } else {
        Write-Host 'Server runs until Ctrl+C.'
        Wait-Process -Id $server.Id
    }
} finally {
    if (-not $server.HasExited) {
        Stop-Process -Id $server.Id -Force
        Write-Host 'fsip-serverd stopped.'
    }
}
