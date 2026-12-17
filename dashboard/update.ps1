<#
.SYNOPSIS
  Update an installed Merlit after `git pull`: rebuild, reinstall `merlit`, refresh the Data root templates.

.DESCRIPTION
  1. Stops the Word service, when it runs, and starts it again at the end, also after a failure. Then
     checks that no other `merlit` process is running (the Dashboard is one): Windows locks a running .exe, so
     `cargo install` would fail half-way. With -StopRunning they are stopped instead (this also ends
     `merlit mcp` servers started by coding agents; restart those sessions afterwards).
  2. (optional, -Pull) git pull --ff-only.
  3. Runs dashboard/install.ps1: front end, then `cargo install --path crates/merlit` (the Dashboard
     included), then `merlit setup`, which asks once for the library folder (the Data root) with the
     current one filled in. -Data <path> skips the question and SAVES that folder as the library folder.
  4. `merlit data update` with the new binary: rewrites the template files of the library folder just
     chosen. Skipped, and said so, when no library is set (a cancelled question). -SkipData skips this
     step and the question.
  5. Prints the build before and after, and the CHANGELOG "Unreleased" entries that mention upgrading.

.EXAMPLE
  git pull; ./dashboard/update.ps1
  ./dashboard/update.ps1 -Pull                 # pull and update in one step
  ./dashboard/update.ps1 -StopRunning          # stop a running Dashboard / merlit first
  ./dashboard/update.ps1 -Data D:/papers       # save D:/papers as the library folder, refresh its templates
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
. (Join-Path $PSScriptRoot 'word-service.ps1')

function Get-MerlitBuild {
    $cmd = Get-Command merlit -ErrorAction SilentlyContinue
    if (-not $cmd) { return '(not installed)' }
    (& $cmd.Source --version) -join ' '
}

try {
    # 1. A running merlit.exe (the Word service, the Dashboard, `merlit mcp`) blocks the overwrite.
    Invoke-WordService stop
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
    # install.ps1 asks for the library folder (-Data skips the question, -SkipData leaves it out).
    $installArgs = @{ Pull = $Pull; SkipSetup = $SkipData }
    if ($Data) { $installArgs.Data = $Data }
    & (Join-Path $PSScriptRoot 'install.ps1') @installArgs

    $after = Get-MerlitBuild
} finally { Invoke-WordService start } # install.ps1 started it already, unless it was not reached

# 4. Refresh the Data root's template files with the new binary.
if ($SkipData) {
    Write-Host '==> Skipping merlit data update (-SkipData)' -ForegroundColor Yellow
} else {
    $merlit = (Get-Command merlit -ErrorAction Stop).Source
    $dataArgs = if ($Data) { @('--data', $Data) } else { @() }
    Write-Host '==> merlit data update' -ForegroundColor Cyan
    & $merlit @dataArgs data update
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "Template refresh skipped: merlit data update failed (exit $LASTEXITCODE), see its message above. If no library folder is set, run: merlit setup, then: merlit data update"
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
