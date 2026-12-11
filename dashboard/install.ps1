<#
.SYNOPSIS
  Install or update the LiterArthur dashboard: build the front end, then the release binary.

.DESCRIPTION
  1. (optional, -Pull) git pull --ff-only in the repository.
  2. npm install + npm run build in dashboard/web (writes web/dist).
  3. cargo build --release (embeds web/dist in target/release/literarthur-dashboard.exe).
  4. cargo install --path crates/cli (the `literarthur` command, on PATH via ~/.cargo/bin), then
     `literarthur install-hooks` (the pre-commit hook that runs `literarthur check`).
  5. (optional, -Run) start the built binary (the Data root comes from LITERARTHUR_DATA or the User config).

  Start batches from the built binary, not `cargo run` (see README, Task stack).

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
$exe = Join-Path $repo 'target/release/literarthur-dashboard.exe'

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

    Invoke-Step 'cargo build --release' { cargo build --release -p literarthur-dashboard }

    Invoke-Step 'cargo install literarthur' { cargo install --path crates/cli --locked --force }

    # The pre-commit hook runs `literarthur check`; refresh it (a hook another tool wrote is kept).
    Write-Host "==> literarthur install-hooks" -ForegroundColor Cyan
    & literarthur install-hooks
    if ($LASTEXITCODE -ne 0) { Write-Warning "pre-commit hook not installed (see above); run 'literarthur install-hooks --force' to replace it" }

    Write-Host "Built: $exe" -ForegroundColor Green

    if ($Run) {
        Write-Host "==> Starting on http://127.0.0.1:$Port (Ctrl+C to stop)" -ForegroundColor Cyan
        & $exe --port $Port
    }
} finally { Pop-Location }
