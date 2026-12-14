<#
.SYNOPSIS
  Install or update Merlit: build the Dashboard front end, then install the `merlit` command.

.DESCRIPTION
  1. (optional, -Pull) git pull --ff-only in the repository.
  2. npm install + npm run build in dashboard/web (writes web/dist).
  3. cargo install --path crates/merlit (the `merlit` command, the Dashboard embedding web/dist
     included, on PATH via ~/.cargo/bin).
  4. (optional, -Run) start `merlit dashboard` (the Data root comes from MERLIT_DATA or the User config).

  Start batches from the installed `merlit dashboard`, not `cargo run` (see README, Task stack).

.EXAMPLE
  ./dashboard/install.ps1               # build / rebuild
  ./dashboard/install.ps1 -Pull -Run    # update from git, rebuild, start on 7878
  ./dashboard/install.ps1 -Run -Port 8000
#>
[CmdletBinding()]
param(
    [switch]$Pull,
    [switch]$Run,
    [int]$Port = 7878
)

$ErrorActionPreference = 'Stop'
$dashboard = $PSScriptRoot
$repo = Split-Path $dashboard -Parent
$web = Join-Path $dashboard 'web'

function Invoke-Step([string]$Label, [scriptblock]$Body) {
    Write-Host "==> $Label" -ForegroundColor Cyan
    & $Body
    if ($LASTEXITCODE -ne 0) { throw "$Label failed (exit $LASTEXITCODE)" }
}

foreach ($tool in 'npm', 'cargo') {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "$tool not found on PATH. Install Node.js (npm) and Rust (cargo) first."
    }
}

Push-Location $repo
try {
    if ($Pull) { Invoke-Step 'git pull' { git pull --ff-only } }

    Push-Location $web
    try {
        Invoke-Step 'npm install' { npm install --no-audit --no-fund }
        Invoke-Step 'npm run build' { npm run build }
    } finally { Pop-Location }

    Invoke-Step 'cargo install merlit' { cargo install --path crates/merlit --locked --force }

    $exe = (Get-Command merlit -ErrorAction SilentlyContinue).Source
    if ($exe) {
        Write-Host "Installed: $exe" -ForegroundColor Green
    } else {
        Write-Warning 'merlit is installed but not on PATH: add ~/.cargo/bin to PATH.'
    }

    if ($Run) {
        if (-not $exe) { throw 'cannot start the Dashboard: merlit is not on PATH.' }
        Write-Host "==> Starting on http://127.0.0.1:$Port (Ctrl+C to stop)" -ForegroundColor Cyan
        & $exe dashboard --port $Port
    }
} finally { Pop-Location }
