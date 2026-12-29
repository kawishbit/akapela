# The everyday commands, for PowerShell. dev.sh is the same for Git Bash,
# WSL, Linux and macOS. Settings come from rs/.env (copy rs/.env.example).
#
#   rs\scripts\dev.ps1 app                       the desktop App
#   rs\scripts\dev.ps1 server                    the Server, with the Web App if it is built
#   rs\scripts\dev.ps1 web                       build the Web App, then serve it
#   rs\scripts\dev.ps1 tools                     fetch the pinned yt-dlp and Deno
#   rs\scripts\dev.ps1 listen <wav> [s]          stretch listening test
#   rs\scripts\dev.ps1 listen-effects <wav> [s]  Effects listening test
#   rs\scripts\dev.ps1 check                     fmt, clippy and tests, as CI runs them
#
# The web and listening commands run their bash scripts through Git Bash.

param(
    [Parameter(Position = 0)] [string] $Command = 'help',
    [Parameter(Position = 1, ValueFromRemainingArguments = $true)] [string[]] $Rest = @()
)
$ErrorActionPreference = 'Stop'
$rs = Split-Path $PSScriptRoot -Parent
$root = Split-Path $rs -Parent
$toolsDir = Join-Path $rs 'target\dev-tools\windows-x86_64'

function Invoke-Checked {
    param([string] $Program, [string[]] $Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

# Git's own bash: plain `bash` on Windows is often WSL's, which would build Linux artifacts.
function Get-GitBash {
    $candidates = @("$env:ProgramFiles\Git\bin\bash.exe", "${env:ProgramFiles(x86)}\Git\bin\bash.exe")
    $git = Get-Command git -ErrorAction SilentlyContinue
    if ($git) { $candidates += Join-Path (Split-Path (Split-Path $git.Source -Parent) -Parent) 'bin\bash.exe' }
    $found = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $found) { throw 'This needs Git Bash (Git for Windows): https://git-scm.com/download/win' }
    $found
}

# Whether the shell or rs\.env already says where a variable points.
function Test-Configured {
    param([string] $Name)
    if ([Environment]::GetEnvironmentVariable($Name)) { return $true }
    $envFile = Join-Path $rs '.env'
    (Test-Path $envFile) -and [bool](Select-String -Path $envFile -Pattern "^\s*(export\s+)?$Name=." -Quiet)
}

function Get-Tools {
    if (-not ((Test-Path "$toolsDir\yt-dlp.exe") -and (Test-Path "$toolsDir\deno.exe"))) {
        Invoke-Checked cargo @('run', '--quiet', '-p', 'akapela-server', '--bin', 'fetch-binaries', '--', $toolsDir)
    }
}

function Resolve-Wav {
    param([string[]] $Arguments, [string] $Usage)
    if ($Arguments.Count -lt 1) { throw "usage: dev.ps1 $Usage <backing.wav> [seconds]" }
    # Forward slashes: bash and cargo both read E:/... as it is.
    (Resolve-Path $Arguments[0]).Path -replace '\\', '/'
}

# A WAV path is read from where you are, before anything changes directory.
$wav = $null
if ($Command -in 'listen', 'listen-effects') { $wav = Resolve-Wav $Rest $Command }

Push-Location $rs
# Variables set here are put back afterwards, so nothing leaks into your session.
$saved = @{ AKAPELA_YTDLP = $env:AKAPELA_YTDLP; AKAPELA_JS_RUNTIME = $env:AKAPELA_JS_RUNTIME }
try {
    switch ($Command) {
        'app' {
            Invoke-Checked cargo (@('run', '-p', 'akapela-app') + $Rest)
        }
        'server' {
            if (-not (Test-Configured 'AKAPELA_YTDLP')) {
                Get-Tools
                $env:AKAPELA_YTDLP = "$toolsDir\yt-dlp.exe"
                if (-not (Test-Configured 'AKAPELA_JS_RUNTIME')) { $env:AKAPELA_JS_RUNTIME = "$toolsDir\deno.exe" }
            }
            $web = @()
            if (Test-Path (Join-Path $rs 'target\web\index.html')) { $web = @('--web', 'target/web') }
            Invoke-Checked cargo (@('run', '-p', 'akapela-server', '--') + $web + $Rest)
        }
        'web' {
            Invoke-Checked (Get-GitBash) (@('scripts/build-web.sh') + $Rest)
            & $PSCommandPath server
        }
        'tools' {
            Get-Tools
            Write-Output "yt-dlp and Deno are in $toolsDir"
        }
        { $_ -in 'listen', 'listen-effects' } {
            Pop-Location; Push-Location $root
            $script = if ($Command -eq 'listen') { 'rs/scripts/listening-test.sh' } else { 'rs/scripts/effects-listening-test.sh' }
            Invoke-Checked (Get-GitBash) (@($script, $wav) + ($Rest | Select-Object -Skip 1))
        }
        'check' {
            Invoke-Checked cargo @('fmt', '--all', '--check')
            Invoke-Checked cargo @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
            Invoke-Checked cargo @('test', '--workspace')
        }
        { $_ -in 'help', '-h', '--help' } {
            Get-Content $PSCommandPath | Select-Object -First 13 | ForEach-Object { $_ -replace '^# ?', '' }
        }
        default {
            throw "Unknown command: $Command (try: dev.ps1 help)"
        }
    }
}
finally {
    foreach ($name in $saved.Keys) {
        if ($saved[$name]) { Set-Item "Env:$name" -Value $saved[$name] }
        else { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
    }
    Pop-Location
}
