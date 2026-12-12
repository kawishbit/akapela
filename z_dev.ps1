#requires -Version 7.0
<#
.SYNOPSIS
  Runs Akapela locally.

.DESCRIPTION
  ./z_dev.ps1               the web app        http://localhost:3000
  ./z_dev.ps1 desktop       the desktop window over the web app
  ./z_dev.ps1 site          the landing page   http://localhost:3001
  ./z_dev.ps1 stop          stop whatever is on 3000 and 3001 (and the Dashboard)

  The ports are fixed in nuxt.config.ts and site/astro.config.mjs, so plain
  `pnpm dev` uses them too. If something is already on the port, it is used
  rather than started again. `pnpm install` runs first wherever package.json
  or pnpm-lock.yaml changed since the last install.

.PARAMETER Telemetry
  Also run the standalone Aspire Dashboard in Docker (http://localhost:18888)
  and send the app's traces and logs to it.

.PARAMETER Preview
  With `site`: build the page and serve the result, as Vercel would.
#>
[CmdletBinding()]
param(
  [Parameter(Position = 0)]
  [ValidateSet('web', 'desktop', 'site', 'stop')]
  [string]$Command = 'web',
  [switch]$Telemetry,
  [switch]$Preview
)

$ErrorActionPreference = 'Stop'

$repoRoot = $PSScriptRoot
$appPort = 3000
$sitePort = 3001
$dashboard = 'akapela-dashboard'

function Write-Step([string]$Message) { Write-Host "==> $Message" -ForegroundColor Cyan }

# pnpm writes node_modules/.modules.yaml on every install, so a newer manifest
# or lockfile means the install is out of date.
function Update-Install([string]$Dir) {
  $marker = Join-Path $Dir 'node_modules/.modules.yaml'
  $stale = -not (Test-Path $marker)
  foreach ($file in 'package.json', 'pnpm-lock.yaml') {
    $path = Join-Path $Dir $file
    if (-not $stale -and (Test-Path $path) -and (Get-Item $path).LastWriteTimeUtc -gt (Get-Item $marker).LastWriteTimeUtc) {
      $stale = $true
    }
  }
  if (-not $stale) { return }
  Write-Step "pnpm install in $Dir"
  Push-Location $Dir
  try {
    pnpm install
    if ($LASTEXITCODE -ne 0) { throw "pnpm install failed in $Dir." }
    # A no-op install leaves the marker alone; touch it so this does not repeat.
    (Get-Item $marker).LastWriteTimeUtc = [DateTime]::UtcNow
  }
  finally { Pop-Location }
}

function Get-Listener([int]$Port) {
  Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue | Select-Object -First 1
}

function Stop-Port([int]$Port) {
  $listener = Get-Listener $Port
  if (-not $listener) { return }
  Write-Step "Stopping what is on port $Port (pid $($listener.OwningProcess))"
  & taskkill /T /F /PID $listener.OwningProcess *> $null
}

function Start-Dashboard {
  if (-not (docker ps -q --filter "name=^$dashboard$")) {
    Write-Step 'Starting the Aspire Dashboard'
    docker run -d --rm --name $dashboard -p 127.0.0.1:18888:18888 -p 127.0.0.1:18889:18889 `
      -e ASPIRE_DASHBOARD_UNSECURED_ALLOW_ANONYMOUS=true `
      mcr.microsoft.com/dotnet/aspire-dashboard:13.5 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not start the Dashboard. Is Docker running?' }
  }
  Write-Host 'Dashboard: http://localhost:18888' -ForegroundColor Green
  $env:OTEL_EXPORTER_OTLP_ENDPOINT = 'http://localhost:18889'
  $env:OTEL_SERVICE_NAME = 'akapela-app'
}

foreach ($tool in 'node', 'pnpm') {
  if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is not on PATH." }
}

switch ($Command) {
  'web' {
    if (Get-Listener $appPort) { Write-Host "The web app is already running: http://localhost:$appPort" -ForegroundColor Green; return }
    Update-Install $repoRoot
    if ($Telemetry) { Start-Dashboard }
    Push-Location $repoRoot
    try { pnpm dev } finally { Pop-Location; Remove-Item Env:OTEL_* -ErrorAction SilentlyContinue }
  }

  'desktop' {
    Update-Install (Join-Path $repoRoot 'desktop')
    $server = $null
    if (-not (Get-Listener $appPort)) {
      Update-Install $repoRoot
      if ($Telemetry) { Start-Dashboard }
      Write-Step "Starting the web app in the background on http://localhost:$appPort"
      $server = Start-Process cmd.exe -ArgumentList '/c', 'pnpm dev' -WorkingDirectory $repoRoot -WindowStyle Hidden -PassThru
      Remove-Item Env:OTEL_* -ErrorAction SilentlyContinue
    }
    # The window waits for the web app on its own and opens it once it answers.
    Push-Location (Join-Path $repoRoot 'desktop')
    try {
      $env:AKAPELA_SERVER_URL = "http://localhost:$appPort"
      pnpm run dev
    }
    finally {
      Pop-Location
      Remove-Item Env:AKAPELA_SERVER_URL -ErrorAction SilentlyContinue
      if ($server -and -not $server.HasExited) { & taskkill /T /F /PID $server.Id *> $null }
    }
  }

  'site' {
    if (Get-Listener $sitePort) { Write-Host "The landing page is already running: http://localhost:$sitePort" -ForegroundColor Green; return }
    $siteDir = Join-Path $repoRoot 'site'
    Update-Install $siteDir
    Push-Location $siteDir
    try {
      if ($Preview) {
        pnpm build
        if ($LASTEXITCODE -ne 0) { throw 'astro build failed.' }
        pnpm preview
      }
      else { pnpm dev }
    }
    finally { Pop-Location }
  }

  'stop' {
    Stop-Port $appPort
    Stop-Port $sitePort
    if ((Get-Command docker -ErrorAction SilentlyContinue) -and (docker ps -q --filter "name=^$dashboard$")) {
      Write-Step 'Stopping the Aspire Dashboard'
      docker stop $dashboard | Out-Null
    }
  }
}
