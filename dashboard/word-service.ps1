# Dot-sourced by install.ps1 and update.ps1: stop or start the Word service of the installed merlit (`merlit word
# stop|start`). It runs merlit.exe, which Windows does not let cargo replace meanwhile. Both do nothing while the Word
# pane is off; neither makes Windows ask anything.
function Invoke-WordService([ValidateSet('stop', 'start')][string]$Action) {
    $cmd = Get-Command merlit -ErrorAction SilentlyContinue
    if ($env:OS -ne 'Windows_NT' -or -not $cmd) { return }
    $below = $env:CARGO_MANIFEST_DIR # set below a `cargo run`, where merlit refuses to look at the account
    $env:CARGO_MANIFEST_DIR = $null
    $ErrorActionPreference = 'Continue' # Windows PowerShell 5.1 takes what merlit writes to stderr for an error
    try { $said = (& $cmd.Source word $Action 2>&1 | ForEach-Object { "$_" }) -join "`n" }
    catch { return } # a program file that Windows cannot run: the install replaces it
    finally { $env:CARGO_MANIFEST_DIR = $below }
    # 1: merlit says why it could not. An older merlit, which has no service, does not know the command: 2.
    if ($LASTEXITCODE -eq 1) {
        if ($Action -eq 'stop') { throw "cannot stop the Word service, so merlit is not replaced: $said" }
        Write-Warning "The Word service does not run again: $said`nRun: merlit word enable"
    } elseif ($LASTEXITCODE -eq 0 -and $said) {
        Write-Host "==> $said" -ForegroundColor Cyan
    }
}
