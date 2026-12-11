#requires -Version 7.0
<#
.SYNOPSIS
  Runs `pnpm install` in every location this repo needs it.

.DESCRIPTION
  There is no pnpm workspace here on purpose (see AGENTS.md / ADR 0009):
  `desktop/` carries Electron, a several-hundred-megabyte development-only
  dependency the root install (the one the Dockerfile runs) must never see,
  and `site/` is the Website, built on its own by Vercel. That means three
  independent `pnpm install`s instead of one, which is easy to forget after
  a fresh clone or a lockfile change. This runs them all: the repo root,
  then `desktop/`, then `site/`.

  `./z_dev.ps1` already installs what it needs when it is out of date; this
  is for installing everything up front.

.PARAMETER SkipDesktop
  Skip the `desktop/` install.

.PARAMETER SkipSite
  Skip the `site/` install.
#>
[CmdletBinding()]
param(
  [switch]$SkipDesktop,
  [switch]$SkipSite
)

$ErrorActionPreference = 'Stop'

$repoRoot = $PSScriptRoot

function Install-In {
  param([string]$Label, [string]$Dir)

  Write-Host "==> pnpm install ($Label)" -ForegroundColor Cyan
  Push-Location $Dir
  try {
    pnpm install
    if ($LASTEXITCODE -ne 0) {
      throw "pnpm install failed in $Dir (exit code $LASTEXITCODE)"
    }
  }
  finally {
    Pop-Location
  }
}

Install-In -Label 'root' -Dir $repoRoot

if (-not $SkipDesktop) { Install-In -Label 'desktop/' -Dir (Join-Path $repoRoot 'desktop') }
else { Write-Host '==> Skipping desktop/ (-SkipDesktop)' -ForegroundColor DarkGray }

if (-not $SkipSite) { Install-In -Label 'site/' -Dir (Join-Path $repoRoot 'site') }
else { Write-Host '==> Skipping site/ (-SkipSite)' -ForegroundColor DarkGray }

Write-Host 'All installs complete.' -ForegroundColor Green
