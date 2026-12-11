#requires -Version 7.0
<#
.SYNOPSIS
  One command to run Akapela locally — the web app or the desktop app — and
  to clean up a dev server left running behind you.

.DESCRIPTION
  ./z_dev.ps1               the web app (`pnpm dev`), in this terminal
  ./z_dev.ps1 desktop       the desktop window over a hot-reloading dev server
  ./z_dev.ps1 stop          stop the dev server (and Dashboard) for this repo

  Before starting anything it:
    * checks node and pnpm are on PATH, and warns about ffmpeg and yt-dlp,
      which the app shells out to;
    * runs `pnpm install` in each directory the command needs (the root, and
      desktop/ for `desktop`), but only where package.json or pnpm-lock.yaml
      changed since that directory's last install;
    * looks for a Nuxt dev server already running for this checkout (a
      `pnpm dev` in another terminal, or one an earlier run left behind).
      There can only be one, because they share `.nuxt/`. `web` tells you
      where it is, `desktop` points the window at it, and `-Fresh` stops it
      and starts over.

  `desktop` runs a dev server in the background when none is running, and
  stops it again when you close the window or press Ctrl+C. Its output goes
  to a log file whose path is printed, and that file is kept.

.PARAMETER Command
  web (default), desktop, or stop.

.PARAMETER Telemetry
  Also start the standalone Aspire Dashboard in Docker and point the app's
  OpenTelemetry at it, so requests, Jobs, and browser console errors show up
  as traces and logs at http://localhost:18888. It keeps running until
  `./z_dev.ps1 stop`.

.PARAMETER Fresh
  Stop a dev server that is already running for this repo and start a new one.

.PARAMETER SkipInstall
  Skip the `pnpm install` checks entirely.

.PARAMETER TimeoutSeconds
  How long `desktop` waits for a dev server it started to report its port.
#>
[CmdletBinding()]
param(
  [Parameter(Position = 0)]
  [ValidateSet('web', 'desktop', 'stop')]
  [string]$Command = 'web',
  [switch]$Telemetry,
  [switch]$Fresh,
  [switch]$SkipInstall,
  [int]$TimeoutSeconds = 180
)

$ErrorActionPreference = 'Stop'

$repoRoot = $PSScriptRoot
$desktopDir = Join-Path $repoRoot 'desktop'

# The standalone Aspire Dashboard: an OTLP collector with a UI, no AppHost.
$dashboardName = 'akapela-dashboard'
$dashboardImage = 'mcr.microsoft.com/dotnet/aspire-dashboard:13.5'
$dashboardUrl = 'http://localhost:18888'
$otlpEndpoint = 'http://localhost:18889'

function Write-Step([string]$Message) { Write-Host "==> $Message" -ForegroundColor Cyan }
function Write-Note([string]$Message) { Write-Host "    $Message" -ForegroundColor DarkGray }
function Write-Warn([string]$Message) { Write-Host "    ! $Message" -ForegroundColor Yellow }

# --- Tools ---------------------------------------------------------------

function Assert-Tool([string]$Name, [string]$Hint) {
  if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
    throw "$Name is not on PATH. $Hint"
  }
}

function Test-Tools {
  Assert-Tool node 'Install Node 22 or later: https://nodejs.org'
  Assert-Tool pnpm 'Run `corepack enable` (ships with Node), then open a new terminal.'
  if ($Telemetry) {
    Assert-Tool docker '-Telemetry runs the Dashboard in Docker: https://docs.docker.com/get-docker/'
  }
  # The app starts without these but loses features, so only warn.
  $optional = [ordered]@{
    ffmpeg = 'no Track can be imported and no Mix rendered (winget install Gyan.FFmpeg)'
    'yt-dlp' = 'YouTube imports will fail (winget install yt-dlp.yt-dlp)'
  }
  foreach ($name in $optional.Keys) {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) {
      Write-Warn "$name is not on PATH: $($optional[$name])."
    }
  }
}

# --- Installs ------------------------------------------------------------

# pnpm writes node_modules/.modules.yaml on every install, so a manifest or
# lockfile newer than it means the install is out of date.
function Update-Install([string]$Label, [string]$Dir) {
  if ($SkipInstall) { return }
  $marker = Join-Path $Dir 'node_modules/.modules.yaml'
  $stale = -not (Test-Path $marker)
  if (-not $stale) {
    $installedAt = (Get-Item $marker).LastWriteTimeUtc
    foreach ($file in 'package.json', 'pnpm-lock.yaml') {
      $path = Join-Path $Dir $file
      if ((Test-Path $path) -and (Get-Item $path).LastWriteTimeUtc -gt $installedAt) {
        $stale = $true
      }
    }
  }
  if (-not $stale) { return }

  Write-Step "pnpm install ($Label)"
  Push-Location $Dir
  try {
    pnpm install
    if ($LASTEXITCODE -ne 0) { throw "pnpm install failed in $Dir (exit code $LASTEXITCODE)." }
    # An install with nothing to do leaves the marker alone; touch it so the
    # next run does not install again.
    if (Test-Path $marker) { (Get-Item $marker).LastWriteTimeUtc = [DateTime]::UtcNow }
  }
  finally {
    Pop-Location
  }
}

# --- Telemetry -----------------------------------------------------------

function Test-Dashboard {
  $running = docker ps --filter "name=^$dashboardName$" --format '{{.Names}}' 2>$null
  return [bool]$running
}

function Start-Dashboard {
  if (-not (Test-Dashboard)) {
    Write-Step 'Starting the Aspire Dashboard in Docker'
    # Anonymous access is fine: it listens on this machine only.
    docker run -d --rm --name $dashboardName `
      -p 127.0.0.1:18888:18888 -p 127.0.0.1:18889:18889 `
      -e ASPIRE_DASHBOARD_UNSECURED_ALLOW_ANONYMOUS=true `
      -e DOTNET_DASHBOARD_UNSECURED_ALLOW_ANONYMOUS=true `
      $dashboardImage | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not start the Dashboard container. Is Docker running?' }
  }
  # Docker can fail to bind a host port without failing the run (Windows
  # reserves port ranges for Hyper-V), which would mean traces with nowhere to go.
  if (-not (docker port $dashboardName 18889/tcp 2>$null)) {
    docker stop $dashboardName | Out-Null
    throw 'The Dashboard could not bind port 18889 on this machine; something else holds it or Windows has reserved it (netsh int ipv4 show excludedportrange protocol=tcp).'
  }
  Write-Host "Dashboard: $dashboardUrl" -ForegroundColor Green
}

function Stop-Dashboard {
  if ((Get-Command docker -ErrorAction SilentlyContinue) -and (Test-Dashboard)) {
    Write-Step 'Stopping the Aspire Dashboard'
    docker stop $dashboardName | Out-Null
  }
}

# Everything the app needs to start exporting; unset, it exports nothing.
function Set-TelemetryEnv([bool]$On) {
  if ($On) {
    $env:OTEL_EXPORTER_OTLP_ENDPOINT = $otlpEndpoint
    $env:OTEL_SERVICE_NAME = 'akapela-app'
  }
  else {
    Remove-Item Env:OTEL_EXPORTER_OTLP_ENDPOINT, Env:OTEL_SERVICE_NAME -ErrorAction SilentlyContinue
  }
}

# --- Finding a dev server that is already running ------------------------

function Test-Url([string]$Url) {
  try {
    $null = Invoke-WebRequest -Uri $Url -TimeoutSec 3 -SkipHttpErrorCheck -UseBasicParsing
    return $true
  }
  catch {
    return $false
  }
}

# Returns @{ Pid; Port; Url } for a Nuxt dev server running out of this
# checkout, or $null. Matches on the node process whose command line runs
# this repo's own nuxt with `dev`, whoever started it.
function Find-DevServer {
  $needle = ($repoRoot -replace '/', '\').TrimEnd('\') + '\node_modules\'
  $candidates = Get-CimInstance Win32_Process -Filter "Name='node.exe'" -ErrorAction SilentlyContinue |
    Where-Object {
      $_.CommandLine -and
      $_.CommandLine.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and
      $_.CommandLine -match 'nuxt(\.mjs)?"?\s+"?dev\b'
    }

  foreach ($proc in $candidates) {
    $ports = @()
    if ($proc.CommandLine -match '--port"?\s+"?(\d+)') { $ports += [int]$Matches[1] }
    $ports += Get-NetTCPConnection -State Listen -OwningProcess $proc.ProcessId -ErrorAction SilentlyContinue |
      Select-Object -ExpandProperty LocalPort
    $ports = @($ports | Select-Object -Unique)
    # The process alone means a server is running, ready or not: a cold Nuxt
    # can take a while to answer its first request. Asking over HTTP only
    # picks the right port when it listens on more than one.
    $port = $ports | Where-Object { $ports.Count -eq 1 -or (Test-Url "http://localhost:$_") } | Select-Object -First 1
    if (-not $port) { $port = $ports | Select-Object -First 1 }
    return @{
      Pid = $proc.ProcessId
      Port = $port
      Url = if ($port) { "http://localhost:$port" } else { '(port not known yet)' }
    }
  }
  return $null
}

function Stop-Tree([int]$ProcessId) {
  # `pnpm dev` is cmd.exe -> pnpm -> node; /T takes the whole tree.
  & taskkill /T /F /PID $ProcessId *> $null
}

function Stop-DevServer($Server) {
  Write-Step "Stopping the dev server on $($Server.Url) (pid $($Server.Pid))"
  Stop-Tree $Server.Pid
  # Nuxt's lock would otherwise outlive the process it names.
  Remove-Item (Join-Path $repoRoot '.nuxt/nuxt.lock') -ErrorAction SilentlyContinue
}

function Resolve-Existing {
  $server = Find-DevServer
  if ($server -and $Fresh) {
    Stop-DevServer $server
    Start-Sleep -Milliseconds 500
    return $null
  }
  return $server
}

function Write-ExistingHint($Server) {
  Write-Host "A dev server is already running for this repo on $($Server.Url) (pid $($Server.Pid))." -ForegroundColor Green
  Write-Note 'Only one can run at a time. To replace it: ./z_dev.ps1 <command> -Fresh, or ./z_dev.ps1 stop'
  if ($Telemetry) {
    Write-Warn 'Telemetry follows however that server was started; add -Fresh to restart it exporting.'
  }
}

# --- Commands ------------------------------------------------------------

function Invoke-Web {
  $existing = Resolve-Existing
  if ($existing) { Write-ExistingHint $existing; return }

  Update-Install 'root' $repoRoot
  if ($Telemetry) { Start-Dashboard }
  Write-Step 'Starting the web app (Ctrl+C to stop)'
  Push-Location $repoRoot
  try {
    $env:NUXT_LOCK = '1'
    Set-TelemetryEnv $Telemetry
    pnpm dev
  }
  finally {
    Pop-Location
    Remove-Item Env:NUXT_LOCK -ErrorAction SilentlyContinue
    Set-TelemetryEnv $false
  }
}

function Invoke-Desktop {
  Update-Install 'desktop/' $desktopDir

  $existing = Resolve-Existing
  $devProcess = $null
  $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
  $outLog = Join-Path ([IO.Path]::GetTempPath()) "akapela-dev-server-$stamp.log"
  $errLog = Join-Path ([IO.Path]::GetTempPath()) "akapela-dev-server-$stamp.err.log"

  try {
    if ($existing) {
      if (-not $existing.Port) {
        throw "A dev server is starting for this repo (pid $($existing.Pid)) but has not opened its port yet. Run this again in a moment."
      }
      $url = $existing.Url
      Write-Step "Using the dev server already running on $url"
      Write-Note 'It keeps running after the window closes.'
      if ($Telemetry) { Write-Warn 'Telemetry follows however that server was started; -Fresh restarts it exporting.' }
    }
    else {
      Update-Install 'root' $repoRoot
      if ($Telemetry) { Start-Dashboard }
      Write-Step 'Starting the web app in the background'
      Write-Note "Its output: $outLog"
      $env:NUXT_LOCK = '1'
      Set-TelemetryEnv $Telemetry
      $devProcess = Start-Process -FilePath 'cmd.exe' -ArgumentList '/c', 'pnpm dev' `
        -WorkingDirectory $repoRoot `
        -RedirectStandardOutput $outLog -RedirectStandardError $errLog `
        -NoNewWindow -PassThru
      Remove-Item Env:NUXT_LOCK -ErrorAction SilentlyContinue
      Set-TelemetryEnv $false

      $port = $null
      $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
      while ((Get-Date) -lt $deadline) {
        $content = Get-Content $outLog -Raw -ErrorAction SilentlyContinue
        if ($content) {
          # Nuxt colours its output, and the escape codes can land inside the URL.
          $content = $content -replace "`e\[[0-9;]*[A-Za-z]", ''
          if ($content -match 'https?://(?:localhost|127\.0\.0\.1|\[::1\]):(\d+)') {
            $port = $Matches[1]
            break
          }
        }
        if ($devProcess.HasExited) {
          Get-Content $outLog, $errLog -ErrorAction SilentlyContinue | Write-Host
          throw 'The dev server exited before it started listening (output above).'
        }
        Start-Sleep -Milliseconds 300
      }
      if (-not $port) {
        Get-Content $outLog, $errLog -ErrorAction SilentlyContinue | Write-Host
        throw "The dev server did not report a port within $TimeoutSeconds seconds (output above). Try -TimeoutSeconds 300 for a cold first start."
      }
      $url = "http://localhost:$port"
      Write-Host "Web app is up on $url" -ForegroundColor Green
    }

    Write-Step 'Starting the desktop window'
    Push-Location $desktopDir
    try {
      $env:AKAPELA_SERVER_URL = $url
      pnpm run dev
    }
    finally {
      Pop-Location
      Remove-Item Env:AKAPELA_SERVER_URL -ErrorAction SilentlyContinue
    }
  }
  finally {
    if ($devProcess -and -not $devProcess.HasExited) {
      Write-Step "Stopping the background dev server (pid $($devProcess.Id))"
      Stop-Tree $devProcess.Id
      Remove-Item (Join-Path $repoRoot '.nuxt/nuxt.lock') -ErrorAction SilentlyContinue
    }
  }
}

function Invoke-Stop {
  $server = Find-DevServer
  if ($server) { Stop-DevServer $server }
  else { Write-Host 'No dev server is running for this repo.' -ForegroundColor Green }
  Stop-Dashboard
}

# --- Main ----------------------------------------------------------------

if ($Command -ne 'stop') { Test-Tools }

switch ($Command) {
  'web' { Invoke-Web }
  'desktop' { Invoke-Desktop }
  'stop' { Invoke-Stop }
}
