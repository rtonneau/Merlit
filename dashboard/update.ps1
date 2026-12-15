<#
.SYNOPSIS
  Update an installed Merlit after `git pull`: rebuild, reinstall `merlit`, refresh the Data root templates.

.DESCRIPTION
  1. Checks that no `merlit` process is running (the Dashboard is one): Windows locks a running .exe, so
     `cargo install` would fail half-way. With -StopRunning they are stopped instead (this also ends
     `merlit mcp` servers started by coding agents; restart those sessions afterwards).
  2. (optional, -Pull) git pull --ff-only.
  3. Runs dashboard/install.ps1: front end, then `cargo install --path crates/merlit` (the Dashboard included).
  4. `merlit data update` with the new binary: rewrites the template files of the Data root
     (from --data, MERLIT_DATA or the User config). Skipped with -SkipData or when no Data root is set.
  5. Prints the build before and after, and the CHANGELOG "Unreleased" entries that mention upgrading.

.EXAMPLE
  git pull; ./dashboard/update.ps1
  ./dashboard/update.ps1 -Pull                 # pull and update in one step
  ./dashboard/update.ps1 -StopRunning          # stop a running Dashboard / merlit first
  ./dashboard/update.ps1 -Data D:/papers       # refresh this Data root's templates
#>
[CmdletBinding()]
param(
    [switch]$Pull,
    [switch]$StopRunning,
    [switch]$SkipData,
    [string]$Data
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent

function Get-MerlitBuild {
    $cmd = Get-Command merlit -ErrorAction SilentlyContinue
    if (-not $cmd) { return '(not installed)' }
    (& $cmd.Source --version) -join ' '
}

# 1. A running merlit.exe (the Dashboard, `merlit mcp`) blocks the overwrite.
$running = @(Get-Process -Name 'merlit' -ErrorAction SilentlyContinue)
if ($running) {
    $list = ($running | ForEach-Object { "  $($_.ProcessName) (pid $($_.Id))" }) -join "`n"
    if (-not $StopRunning) {
        throw "Merlit is running; Windows will not let cargo replace it:`n$list`nClose it (Dashboard, agent sessions using ``merlit mcp``) or rerun with -StopRunning."
    }
    Write-Host "==> Stopping running Merlit processes`n$list" -ForegroundColor Yellow
    $running | Stop-Process -Force
    $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
}

$before = Get-MerlitBuild

# 2-3. Pull (optional) and rebuild through the install script.
& (Join-Path $PSScriptRoot 'install.ps1') -Pull:$Pull

$after = Get-MerlitBuild

# 4. Refresh the Data root's template files with the new binary.
if ($SkipData) {
    Write-Host '==> Skipping merlit data update (-SkipData)' -ForegroundColor Yellow
} else {
    $merlit = (Get-Command merlit -ErrorAction Stop).Source
    $dataArgs = if ($Data) { @('--data', $Data) } else { @() }
    Write-Host '==> merlit data update' -ForegroundColor Cyan
    & $merlit @dataArgs data update
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "merlit data update failed (exit $LASTEXITCODE). Set the Data root (merlit settings set-data <path>) or pass -Data, then run: merlit data update"
    }
}

# 5. Summary.
Write-Host ''
Write-Host "Before: $before"
Write-Host "After:  $after" -ForegroundColor Green
if ($before -eq $after) { Write-Host '(same build: nothing new was compiled into merlit)' -ForegroundColor DarkGray }

$changelog = Join-Path $repo 'CHANGELOG.md'
if (Test-Path $changelog) {
    $lines = Get-Content $changelog
    $start = [Array]::IndexOf($lines, '## Unreleased')
    if ($start -ge 0) {
        $end = $start + 1
        while ($end -lt $lines.Count -and -not $lines[$end].StartsWith('## ')) { $end++ }
        $section = $lines[($start + 1)..($end - 1)] | Where-Object { $_ -match 'upgrad' }
        if ($section) {
            Write-Host "`nCHANGELOG (Unreleased) mentions steps after upgrading:" -ForegroundColor Yellow
            $section | ForEach-Object { Write-Host $_ }
        }
    }
}
