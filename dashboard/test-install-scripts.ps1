<#
.SYNOPSIS
  Test install.ps1 and update.ps1 with stub programs: nothing is built, installed or stopped.

.DESCRIPTION
  Each case runs a script in a child pwsh whose PATH holds only a temp folder of stub `npm`, `cargo`
  and `merlit` programs that log their calls (and nothing else, so the real merlit is never found).
  The stubs are checked to be the ones found before any script runs. update.ps1 looks for running
  `merlit` processes: its cases replace Get-Process and Stop-Process, so that no real process is seen or
  stopped, and -StopRunning is never passed.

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
                "if `"%1`"==`"word`" echo %STUB_WORD_SAYS% 1>&2`r`n" +
                "if `"%1`"==`"word`" exit /b %STUB_WORD_EXIT%`r`n" +
                "if `"%1`"==`"setup`" exit /b %STUB_SETUP_EXIT%`r`n" +
                "if `"%1 %2`"==`"data update`" exit /b %STUB_UPDATE_EXIT%`r`n" +
                "if `"%3 %4`"==`"data update`" exit /b %STUB_UPDATE_EXIT%`r`n" +
                "if `"%1`"==`"--version`" echo merlit 0.0.0-stub`r`nexit /b 0`r`n"
            }
            'cargo' { "@echo off`r`necho cargo %* >> `"%STUB_LOG%`"`r`nexit /b %STUB_CARGO_EXIT%`r`n" }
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
                     [int]$SetupExit = 0, [int]$UpdateExit = 0, [int]$CargoExit = 0, [int]$WordExit = 0,
                     [switch]$MerlitRuns) {
    Remove-Item $log -ErrorAction SilentlyContinue
    $env:PATH = $Stubs
    $env:STUB_LOG = $log
    $env:STUB_SETUP_EXIT = $SetupExit
    $env:STUB_UPDATE_EXIT = $UpdateExit
    $env:STUB_CARGO_EXIT = $CargoExit
    $env:STUB_WORD_EXIT = $WordExit
    $env:STUB_WORD_SAYS = 'what merlit word says'
    # The processes that the script sees are the test's; the functions are found before the cmdlets.
    $seen = if ($MerlitRuns) { "[pscustomobject]@{ ProcessName = 'merlit'; Id = 4242 }" } else { '' }
    $command = "function Get-Process { $seen }; function Stop-Process { throw 'Stop-Process was called' }; & '$Script' $Arguments"
    try {
        $out = & $pwsh -NoProfile -Command $command 2>&1 | Out-String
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
# The calls that matter for the replacement of merlit.exe, in order.
function Order($Case) { (@($Case.Calls | Where-Object { $_ -match '^(cargo install|merlit word)' }) -replace '^cargo install.*', 'cargo' -replace '^merlit word ', '') -join ',' }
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

    # the Word service, which keeps merlit.exe in use
    $c = Invoke-Case $install @()
    Check 'install: the Word service stops before cargo install and starts after it, before setup' ($c.Code -eq 0 -and (Order $c) -eq 'stop,cargo,start' -and
        [array]::IndexOf($c.Calls, 'merlit word start') -lt [array]::IndexOf($c.Calls, 'merlit setup')) $c

    $c = Invoke-Case $install @() -CargoExit 101
    Check 'install, cargo fails: the Word service starts again, and the failure is reported' ($c.Code -ne 0 -and (Order $c) -eq 'stop,cargo,start' -and $c.Out -match 'cargo install merlit failed') $c

    $c = Invoke-Case $install @() -WordExit 2
    Check 'install over a merlit without the word command: goes on, says nothing about it' ($c.Code -eq 0 -and (Count $c 'cargo install') -eq 1 -and $c.Out -notmatch 'Word service|what merlit word says') $c

    $c = Invoke-Case $install @() -WordExit 1
    Check 'install, the Word service cannot be stopped: merlit is not replaced, the reason is shown' ($c.Code -ne 0 -and (Order $c) -eq 'stop,start' -and $c.Out -match 'what merlit word says') $c

    # --- update.ps1 (never sees a real process; -StopRunning never passed)
    $c = Invoke-Case $update @()
    Check 'update: the Word service stops before cargo install and starts after it' ($c.Code -eq 0 -and (Order $c) -match '^stop,(stop,)?cargo,start(,start)?$') $c

    $c = Invoke-Case $update @() -CargoExit 101
    Check 'update, cargo fails: the Word service starts again' ($c.Code -ne 0 -and (Order $c) -match 'cargo,start(,start)?$') $c

    # scenario: installation/Running merlit refuses the update
    $c = Invoke-Case $update @() -MerlitRuns
    Check 'update, merlit runs: refused with its process, and the Word service starts again' ($c.Code -ne 0 -and (Order $c) -eq 'stop,start' -and $c.Out -match '4242') $c

    $c = Invoke-Case $update @() -WordExit 2
    Check 'update of a merlit without the word command: goes on' ($c.Code -eq 0 -and (Count $c 'cargo install') -eq 1 -and $c.Out -notmatch 'what merlit word says') $c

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
} finally {
    $env:PATH = $script:origPath
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

Write-Host "$script:pass passed, $script:fail failed"
if ($script:fail -gt 0) { exit 1 }
