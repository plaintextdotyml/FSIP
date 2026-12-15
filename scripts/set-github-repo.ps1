<#
.SYNOPSIS
  Replaces the placeholder GitHub repository "fsip-org/fsip" in all tracked text files.

.DESCRIPTION
  .\scripts\set-github-repo.ps1 OWNER/NAME          replace and list the changed files
  .\scripts\set-github-repo.ps1 OWNER/NAME -DryRun  only list the files that would change

  Run it once in the public repository after creating it on GitHub, then review with
  `git diff` and commit.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)][string]$Repo,
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$placeholder = 'fsip-org/fsip'
if ($Repo -notmatch '^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9._-]+$') {
    Write-Error 'Usage: .\scripts\set-github-repo.ps1 OWNER/NAME [-DryRun]'
}
if ($Repo -eq $placeholder) { Write-Host "Nothing to do: $Repo is the placeholder itself."; exit 0 }

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    $files = & git grep -lI -F $placeholder -- . ':!scripts/set-github-repo.sh' ':!scripts/set-github-repo.ps1'
    if (-not $files) { Write-Host "No file contains $placeholder."; exit 0 }
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    foreach ($f in $files) {
        $path = Join-Path $root $f
        if ($DryRun) { Write-Host "would change: $f"; continue }
        $bytes = [IO.File]::ReadAllBytes($path)
        $hasBom = $bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF
        $text = [IO.File]::ReadAllText($path, $utf8)
        $text = $text.Replace($placeholder, $Repo)
        [IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($hasBom)))
        Write-Host "changed: $f"
    }
    if (-not $DryRun) { Write-Host "Done. Review with 'git diff' and commit." }
} finally {
    Pop-Location
}
