<#
.SYNOPSIS
Writes the public history: a fresh clone of one branch, filtered down to the software.

.DESCRIPTION
Clones -Branch (default main) of -Source (default: the repository holding this script) with
`--no-local` into -Out, a missing or empty folder, then runs git filter-repo on the clone:
  - keeps only the software paths ($Keep), anchored at the root, minus `__pycache__` folders and
    `.claude/settings.local.json`;
  - maps every author and committer to $Identity (a mailmap built from the clone's own log),
    replaces those old addresses in commit messages and drops their `Claude-Session:` trailer lines
    (a message callback);
  - rewrites, in kept files and commit messages, what the private -Patterns file lists (its
    `regex:...==>...` lines; its `forbid:` lines are for the audit only);
  - prunes the commits the filter empties.
The result has one branch, `main`, and no tags or remotes. Audit it with audit-history.ps1 before
pushing it anywhere. Nothing outside -Out is written, except a temporary folder removed at the end.

-Patterns names a file kept out of the repository (it names private hosts and paths); its format is
described at its top. The same file is given to audit-history.ps1.

Needs git filter-repo (`pip install git-filter-repo`): `git filter-repo`, else `python -m git_filter_repo`.

.EXAMPLE
pwsh tools/publish/filter-history.ps1 -Out .scratch/filtered -Patterns <private>/publish-patterns.txt -Branch main
#>
param(
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Patterns,
    [string]$Branch = 'main',
    [string]$Source
)
$ErrorActionPreference = 'Stop'

$Identity = 'Romain Tonneau <romain.tonneau@unamur.be>'
$IdentityEmail = 'romain.tonneau@unamur.be'

# The software paths. `.gitattributes` (LF line ends; a test reads it) and `.cargo/` (the test
# environment of the workspace) are code configuration the workspace needs to build and test.
$Keep = @('crates/', 'dashboard/', 'templates/', 'tests/', 'tools/', 'assets/', '.claude/',
    '.work/adr/', '.work/GLOSSARY.md', '.work/changelog/', '.work/gps-config.json',
    'Cargo.toml', 'Cargo.lock', 'README.md', 'LICENSE', 'CHANGELOG.md', 'AGENTS.md', 'CLAUDE.md',
    '.gitignore', '.gitattributes', '.cargo/')

# The rewrites of the private patterns file: its `regex:<pattern>==><replacement>` lines.
$Replace = @(Get-Content -Encoding utf8 $Patterns | ForEach-Object { $_.TrimEnd() } |
    Where-Object { $_ -and -not $_.StartsWith('#') -and -not $_.StartsWith('forbid:') })
foreach ($r in $Replace) {
    if ($r -notmatch '^regex:.+==>') { throw "${Patterns}: not a regex:<pattern>==><replacement> or forbid:<pattern> line: $r" }
}

if (-not $Source) { $Source = git -C $PSScriptRoot rev-parse --show-toplevel }
$Out = [IO.Path]::GetFullPath($Out, (Get-Location).Path)
if ((Test-Path $Out) -and (Get-ChildItem -Force $Out | Select-Object -First 1)) { throw "$Out is not empty" }

# git filter-repo, as a git subcommand or as the Python module pip installs.
$filterRepo = @('git', 'filter-repo')
& git filter-repo --version *> $null
if ($LASTEXITCODE -ne 0) {
    $filterRepo = @('python', '-m', 'git_filter_repo')
    & python -m git_filter_repo --version *> $null
    if ($LASTEXITCODE -ne 0) { throw 'git filter-repo not found: install it with pip install git-filter-repo' }
}
$PSNativeCommandUseErrorActionPreference = $true # from here on, a failing git or filter-repo stops the script

function Write-Lines([string]$path, [string[]]$lines) {
    [IO.File]::WriteAllText($path, ($lines -join "`n") + "`n") # LF: filter-repo reads these files line by line
}

git clone --quiet --no-local --no-tags --single-branch --branch $Branch $Source $Out

$work = Join-Path ([IO.Path]::GetTempPath()) "merlit-filter-$([guid]::NewGuid())"
New-Item -ItemType Directory $work | Out-Null
try {
    # Every address of the history, read at run time so none is written into this public script.
    $addresses = @(git -C $Out log --format='%ae%n%ce' | Sort-Object -Unique)
    foreach ($a in $addresses) {
        if ($a -notmatch '^[^\s''"\\<>]+@[^\s''"\\<>]+$') { throw "unexpected author or committer address: $a" }
    }
    $old = @($addresses | Where-Object { $_ -ne $IdentityEmail } | Sort-Object Length -Descending) # longest first: no partial replace

    $mailmap = Join-Path $work 'mailmap'
    Write-Lines $mailmap @($addresses | ForEach-Object { "$Identity <$_>" })

    $callback = Join-Path $work 'message-callback.py'
    $lines = @($old | ForEach-Object { "message = message.replace(b'$_', b'$IdentityEmail')" }) + @(
        'stripped = re.sub(rb"(?m)^Claude-Session:.*(\n|$)", b"", message)',
        'return stripped.rstrip(b"\n") + b"\n" if stripped != message else message')
    Write-Lines $callback $lines

    # The kept paths' exceptions; `filename` is None for a path outside $Keep.
    $dropped = Join-Path $work 'filename-callback.py'
    Write-Lines $dropped @(
        'if filename is None or b"/__pycache__/" in b"/" + filename or filename == b".claude/settings.local.json":',
        '    return None',
        'return filename')

    $expressions = Join-Path $work 'replace.txt'
    Write-Lines $expressions $Replace

    $opts = @()
    foreach ($p in $Keep) { $opts += '--path', $p }
    $opts += '--filename-callback', $dropped
    $opts += '--mailmap', $mailmap, '--message-callback', $callback
    $opts += '--replace-text', $expressions, '--replace-message', $expressions
    $opts += '--prune-empty', 'auto'

    Push-Location $Out
    try {
        & $filterRepo[0] @($filterRepo[1..($filterRepo.Count - 1)] + $opts)
    } finally { Pop-Location }
} finally {
    Remove-Item -Recurse -Force $work
}

if ($Branch -ne 'main') { git -C $Out branch -m $Branch main }

# One branch, main, and nothing else that could carry unfiltered history.
$refs = @(git -C $Out for-each-ref --format='%(refname)')
$remotes = @(git -C $Out remote)
if ($refs.Count -ne 1 -or $refs[0] -ne 'refs/heads/main' -or $remotes.Count) {
    throw "unexpected refs or remotes left in ${Out}: $($refs + $remotes -join ', ')"
}
Write-Output "Filtered $Branch of $Source into $Out (branch main, $(git -C $Out rev-list --count main) commits)."
