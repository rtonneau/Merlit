<#
.SYNOPSIS
  Test install.ps1 and update.ps1 with stub programs: nothing is built, installed or stopped.

.DESCRIPTION
  Each case runs a script in a child pwsh whose PATH holds only a temp folder of stub `npm`, `cargo`
  and `merlit` programs that log their calls (and nothing else, so the real merlit is never found).
  The stubs are checked to be the ones found before any script runs. update.ps1 looks for running
  `merlit` processes: when one runs, its cases are skipped, and -StopRunning is never passed.

.EXAMPLE
  pwsh -NoProfile -File dashboard/test-install-scripts.ps1
#>
$ErrorActionPreference = 'Stop'
$install = Join-Path $PSScriptRoot 'install.ps1'
$update = Join-Path $PSScriptRoot 'update.ps1'
$pwsh = (Get-Process -Id $PID).Path
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("merlit-script-test-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$null = New-Item -ItemType Directory $tmp
$log = Join-Path $tmp 'calls.log'

# Stub folders: full (npm, cargo, merlit), nomerlit, nocargo.
function New-Stubs([string]$Name, [string[]]$Tools) {
    $dir = Join-Path $tmp $Name
    $null = New-Item -ItemType Directory $dir
    foreach ($t in $Tools) {
        $body = switch ($t) {
            'merlit' {
                "@echo off`r`necho merlit %* >> `"%STUB_LOG%`"`r`n" +
                "if `"%1`"==`"setup`" exit /b %STUB_SETUP_EXIT%`r`n" +
                "if `"%1 %2`"==`"data update`" exit /b %STUB_UPDATE_EXIT%`r`n" +
                "if `"%3 %4`"==`"data update`" exit /b %STUB_UPDATE_EXIT%`r`n" +
                "if `"%1`"==`"--version`" echo merlit 0.0.0-stub`r`nexit /b 0`r`n"
            }
            default { "@echo off`r`necho $t %* >> `"%STUB_LOG%`"`r`nexit /b 0`r`n" }
        }
        Set-Content -Path (Join-Path $dir "$t.cmd") -Value $body -Encoding ascii
    }
    $dir
}
$full = New-Stubs 'full' @('npm', 'cargo', 'merlit')
$nomerlit = New-Stubs 'nomerlit' @('npm', 'cargo')
$nocargo = New-Stubs 'nocargo' @('npm', 'merlit')

# Run a script in a child pwsh with PATH = the stub folder only. Returns exit code, output and calls.
function Invoke-Case([string]$Script, [string[]]$Arguments, [string]$Stubs = $full,
                     [int]$SetupExit = 0, [int]$UpdateExit = 0) {
    Remove-Item $log -ErrorAction SilentlyContinue
    $env:PATH = $Stubs
    $env:STUB_LOG = $log
    $env:STUB_SETUP_EXIT = $SetupExit
    $env:STUB_UPDATE_EXIT = $UpdateExit
    try {
        $out = & $pwsh -NoProfile -File $Script @Arguments 2>&1 | Out-String
        $code = $LASTEXITCODE
    } finally { $env:PATH = $script:origPath }
    $calls = if (Test-Path $log) { @(Get-Content $log | ForEach-Object { $_.Trim() }) } else { @() }
    [pscustomobject]@{ Code = $code; Out = $out; Calls = $calls }
}

$script:origPath = $env:PATH
$script:fail = 0
$script:pass = 0
function Check([string]$Name, [bool]$Ok, $Case) {
    if ($Ok) { $script:pass++; Write-Host "ok    $Name" -ForegroundColor Green }
    else {
        $script:fail++
        Write-Host "FAIL  $Name" -ForegroundColor Red
        if ($Case) { Write-Host ("      exit $($Case.Code); calls: " + ($Case.Calls -join ' | ')); Write-Host $Case.Out }
    }
}
function Count($Case, [string]$Pattern) { @($Case.Calls | Where-Object { $_ -match $Pattern }).Count }

try {
    # The stubs must be the programs found first, before any script runs.
    $env:PATH = $full
    foreach ($t in 'npm', 'cargo', 'merlit') {
        $found = (Get-Command $t -ErrorAction Stop).Source
        if ((Split-Path $found -Parent) -ne $full) { throw "stub check: $t resolves to $found, not the stub" }
    }
    $env:PATH = $script:origPath
    $env:MERLIT_CONFIG_DIR = Join-Path $tmp 'config'
    $env:MERLIT_STATE_DIR = Join-Path $tmp 'state'
    # the stubs never run setup, but a real merlit that got through must not touch the Start menu
    $env:MERLIT_ICON_DIR = Join-Path $tmp 'icons'
    $env:CARGO_HOME = Join-Path $tmp 'cargo-home'
    Write-Host "stubs checked: npm, cargo, merlit resolve to $full"

    # --- install.ps1
    # scenario: installation/Source install
    # scenario: installation/Install asks for the library folder
    $c = Invoke-Case $install @()
    Check 'install: runs merlit setup once, with no folder (it asks), exit 0' ($c.Code -eq 0 -and (Count $c '^merlit setup$') -eq 1 -and (Count $c 'cargo install') -eq 1) $c

    # scenario: installation/Given folder skips the question
    $c = Invoke-Case $install @('-Data', 'D:/lib')
    Check 'install -Data: passes the folder to setup, no other setup call' ($c.Code -eq 0 -and (Count $c '^merlit setup --data D:/lib$') -eq 1 -and (Count $c '^merlit setup') -eq 1) $c

    $c = Invoke-Case $install @('-Data', 'D:/bad') -SetupExit 1
    Check 'install -Data unusable: the script fails and reports it, merlit stays installed' ($c.Code -ne 0 -and $c.Out -match 'merlit setup failed' -and $c.Out -match 'stays installed' -and (Count $c 'cargo install') -eq 1) $c

    # scenario: installation/Setup can be left out
    $c = Invoke-Case $install @('-SkipSetup')
    Check 'install -SkipSetup: setup is not run' ($c.Code -eq 0 -and (Count $c '^merlit setup') -eq 0) $c

    # scenario: installation/Program that is not on PATH is warned about
    $c = Invoke-Case $install @() -Stubs $nomerlit
    Check 'install, merlit not on PATH: warns, skips setup with a hint, exit 0' ($c.Code -eq 0 -and $c.Out -match 'not on PATH' -and $c.Out -match 'merlit setup' -and (Count $c '^merlit') -eq 0) $c

    # scenario: installation/Missing tool stops the script
    $c = Invoke-Case $install @() -Stubs $nocargo
    Check 'install, cargo missing: stops before doing anything' ($c.Code -ne 0 -and $c.Out -match 'cargo not found' -and $c.Calls.Count -eq 0) $c

    # --- update.ps1 (looks at real merlit processes: skipped when one runs; -StopRunning never passed)
    if (@(Get-Process -Name merlit -ErrorAction SilentlyContinue).Count -gt 0) {
        Write-Host 'SKIP  update.ps1 cases: a merlit process is running (not stopped by this test)' -ForegroundColor Yellow
    } else {
        # scenario: installation/Templates are refreshed
        $c = Invoke-Case $update @()
        Check 'update: one setup question, then data update, in that order' ($c.Code -eq 0 -and (Count $c '^merlit setup') -eq 1 -and (Count $c 'data update') -eq 1 -and
            ($c.Calls | Select-String -SimpleMatch 'merlit setup' | Select-Object -First 1).LineNumber -lt ($c.Calls | Select-String -SimpleMatch 'data update' | Select-Object -First 1).LineNumber) $c

        $c = Invoke-Case $update @('-Data', 'D:/lib')
        Check 'update -Data: setup gets the folder (no question), templates refreshed there' ($c.Code -eq 0 -and (Count $c '^merlit setup --data D:/lib$') -eq 1 -and (Count $c '^merlit setup') -eq 1 -and (Count $c '^merlit --data D:/lib data update$') -eq 1) $c

        $c = Invoke-Case $update @('-SkipData')
        Check 'update -SkipData: no question and no template refresh' ($c.Code -eq 0 -and (Count $c '^merlit setup') -eq 0 -and (Count $c 'data update') -eq 0) $c

        # scenario: installation/Failed refresh only warns
        $c = Invoke-Case $update @() -UpdateExit 1
        Check 'update, cancelled with no library: exit 0, says the refresh was skipped' ($c.Code -eq 0 -and $c.Out -match 'Template refresh skipped' -and $c.Out -match 'merlit setup') $c

        $c = Invoke-Case $update @('-Data', 'D:/bad') -SetupExit 1
        Check 'update -Data unusable: the script fails and reports it, no refresh' ($c.Code -ne 0 -and $c.Out -match 'merlit setup failed' -and (Count $c 'data update') -eq 0) $c
    }
} finally {
    $env:PATH = $script:origPath
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
