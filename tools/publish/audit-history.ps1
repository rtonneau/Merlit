<#
.SYNOPSIS
Audits a filtered history before it is published: every path, blob and commit message.

.DESCRIPTION
Fails on:
  - a path at the root that is a data path (`merlit data paths`), `.work/sessions`, `.work/idea` or a
    `work-map.*` file;
  - a `*.pdf` or `ocr*.json` file outside `tests/fixture/`;
  - an e-mail address outside the allowlist ($Allowed);
  - a user folder path ($LocalPath) or a tailnet host name ($Tailnet);
  - a match of a pattern of the private -Patterns file (the left side of its `regex:...==>...` lines
    and its `forbid:` lines: machine names, OneDrive and institution paths), kept out of the
    repository so this public script does not name them.
Content rules apply to every blob, every text entry of a zip blob and every commit object (author,
committer, message); UTF-16 text with a BOM is decoded. Each finding names the file (and blob) or the
commit. Prints PASS or FAIL and the pack size; exits 1 on FAIL.

`merlit data paths` comes from $env:MERLIT_BIN, else `merlit` on PATH, else the `target/release` or
`target/debug` build of the repository holding this script.

.EXAMPLE
pwsh tools/publish/audit-history.ps1 -Repo .scratch/filtered -Patterns <private>/publish-patterns.txt
#>
param(
    [Parameter(Mandatory)][string]$Repo,
    [Parameter(Mandatory)][string]$Patterns
)
$ErrorActionPreference = 'Stop'
$Repo = (Resolve-Path $Repo).Path
Add-Type -AssemblyName System.IO.Compression

# The e-mails allowed in the public history: the author, Claude's co-author line, GitHub's no-reply
# addresses, and the reserved example domains the tests use. `*@x.org` is the placeholder domain of
# the Crossref client tests (`me@x.org`, a fake Contact e-mail).
$Allowed = @('romain.tonneau@unamur.be', 'noreply@anthropic.com', '*@users.noreply.github.com',
    'noreply@github.com', '*@example.org', '*@example.com', '*@x.org',
    # Not data, found in the history:
    'local@domain.tld',                               # the Contact e-mail placeholder (UI, docs, validation)
    'a@b.org', 'a@b.co', 'p@o.ie', 'a+b@x.co.uk',     # sample addresses of the e-mail validation tests
    '*@*.example', '*@*.invalid',                     # reserved TLDs (RFC 2606) of tests, incl. the URL userinfo test `7878@evil.example`
    'git@github.com',                                 # the SSH user of a GitHub remote URL, not a mailbox
    'jm@kbswfq.pkbgltMlwbaof')                        # a byte run of the vendored, minified pdf.js worker

# Generic shapes that must not appear: a Windows user folder in any letter case (also with escaped
# separators), a Linux or macOS home folder, a tailnet host name of the `<host>.tail<hex>.ts.net` shape.
# Other tailnet name shapes (a bare `tail<hex>.ts.net`, word-pair names) are not generic here: list the
# real tailnet in the private patterns file. This file is in the history it
# audits, so none of them may match its own text. The lookbehinds start a match only at the start
# of a run of name characters, which keeps long base64-like runs linear instead of quadratic.
$LocalPath = '(?i:[A-Z]:[\\/]+Users[\\/]+)|/home/[A-Za-z0-9._-]+|/Users/[A-Za-z0-9._-]+'
$Tailnet = '(?i)(?<![a-z0-9-])[a-z0-9-]+\.tail[0-9a-f]+\.ts\.net'

# The private patterns: the left side of each `regex:<pattern>==><replacement>` line and each
# `forbid:<pattern>` line.
$Private = @(foreach ($line in Get-Content -Encoding utf8 $Patterns) {
        $line = $line.TrimEnd()
        if (-not $line -or $line.StartsWith('#')) { continue }
        if ($line -match '^regex:(.+?)==>') { $Matches[1] }
        elseif ($line -match '^forbid:(.+)$') { $Matches[1] }
        else { throw "${Patterns}: not a regex:<pattern>==><replacement> or forbid:<pattern> line: $line" }
    })
if (-not $Private.Count) { throw "${Patterns}: no pattern" }
$Email = '(?<![A-Za-z0-9])[A-Za-z0-9][A-Za-z0-9._%+-]*@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}'

function Find-Merlit {
    if ($env:MERLIT_BIN) { return $env:MERLIT_BIN }
    $cmd = Get-Command merlit -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) { return $cmd.Source }
    $root = git -C $PSScriptRoot rev-parse --show-toplevel
    foreach ($b in 'release', 'debug') {
        foreach ($n in 'merlit.exe', 'merlit') {
            $p = Join-Path $root "target/$b/$n"
            if (Test-Path $p -PathType Leaf) { return $p }
        }
    }
    throw "merlit not found (MERLIT_BIN, PATH, target/release, target/debug): build it with 'cargo build -p merlit-cli' first"
}

function Test-Allowed([string]$addr) {
    foreach ($a in $Allowed) { if ($addr -like $a) { return $true } }
    $false
}

$merlit = Find-Merlit
$dataPaths = @(& $merlit data paths)
if ($LASTEXITCODE -ne 0 -or $dataPaths.Count -eq 0) { throw "'$merlit data paths' failed" }

$findings = [Collections.Generic.List[string]]::new()

# Every (blob, path) pair the history ever introduced: `--raw` lists the new blob of each change, `-m`
# diffs a merge against each parent, and a root commit is diffed against the empty tree.
$raw = git -C $Repo -c core.quotePath=false log --all -m --no-renames --raw --no-abbrev --format=
if ($LASTEXITCODE -ne 0) { throw "git log failed in $Repo" }
$pathsOf = @{}
foreach ($line in $raw) {
    if ($line -notmatch '^:\S+ \S+ \S+ (\S+) \S+\t(.+)$') { continue }
    $blob, $path = $Matches[1], $Matches[2]
    if (-not $pathsOf.ContainsKey($blob)) { $pathsOf[$blob] = [Collections.Generic.HashSet[string]]::new() }
    [void]$pathsOf[$blob].Add($path)
}
$allPaths = $pathsOf.Values | ForEach-Object { $_ } | Sort-Object -Unique

foreach ($path in $allPaths) {
    $name = Split-Path $path -Leaf
    foreach ($d in $dataPaths) {
        if ($path -eq $d -or ($d.EndsWith('/') -and $path.StartsWith($d))) { $findings.Add("data path: $path"); break }
    }
    if ($path -match '^\.work/(sessions|idea)/') { $findings.Add("session or idea file: $path") }
    if ($name -like 'work-map.*') { $findings.Add("work map: $path") }
    if (($name -like '*.pdf' -or $name -like 'ocr*.json') -and -not $path.StartsWith('tests/fixture/')) {
        $findings.Add("PDF or OCR output outside tests/fixture: $path")
    }
}

function Test-Text([string]$text, [string]$where) {
    foreach ($m in [regex]::Matches($text, $Email)) {
        if (-not (Test-Allowed $m.Value)) { $findings.Add("e-mail $($m.Value): $where") }
    }
    foreach ($m in [regex]::Matches($text, $LocalPath)) { $findings.Add("local path '$($m.Value)': $where") }
    foreach ($m in [regex]::Matches($text, $Tailnet)) { $findings.Add("tailnet host $($m.Value): $where") }
    for ($i = 0; $i -lt $Private.Count; $i++) {
        foreach ($m in [regex]::Matches($text, $Private[$i])) { $findings.Add("private pattern $($i + 1) '$($m.Value)': $where") }
    }
}

# The content rules on some bytes: UTF-16 when they start with its BOM, else UTF-8 (a binary file is
# scanned as it decodes). A zip (`PK\3\4`) is also opened and each entry scanned the same way, so a
# packed text file is read; an entry that cannot be read is a finding.
function Test-Content([byte[]]$bytes, [string]$where) {
    $text = if ($bytes.Length -ge 2 -and $bytes[0] -eq 0xFF -and $bytes[1] -eq 0xFE) {
        [Text.Encoding]::Unicode.GetString($bytes, 2, $bytes.Length - 2)
    } elseif ($bytes.Length -ge 2 -and $bytes[0] -eq 0xFE -and $bytes[1] -eq 0xFF) {
        [Text.Encoding]::BigEndianUnicode.GetString($bytes, 2, $bytes.Length - 2)
    } else { $utf8.GetString($bytes) }
    Test-Text $text $where
    if ($bytes.Length -lt 4 -or $bytes[0] -ne 0x50 -or $bytes[1] -ne 0x4B -or $bytes[2] -ne 3 -or $bytes[3] -ne 4) { return }
    try {
        $zip = [IO.Compression.ZipArchive]::new([IO.MemoryStream]::new($bytes), [IO.Compression.ZipArchiveMode]::Read)
        try {
            foreach ($e in $zip.Entries) {
                $inner = "$where > $($e.FullName)"
                Test-Text $e.FullName $inner
                $ms = [IO.MemoryStream]::new()
                $stream = $e.Open()
                try { $stream.CopyTo($ms) } finally { $stream.Dispose() }
                Test-Content $ms.ToArray() $inner
            }
        } finally { $zip.Dispose() }
    } catch { $findings.Add("unreadable zip ($($_.Exception.Message)): $where") }
}

# Every object's content in one stream: blobs and commits are scanned (a commit object holds the
# author, committer and message), trees only by their paths above.
$psi = [Diagnostics.ProcessStartInfo]::new('git')
foreach ($a in '-C', $Repo, 'cat-file', '--batch-all-objects', '--unordered', '--batch=%(objectname) %(objecttype) %(objectsize)') {
    $psi.ArgumentList.Add($a)
}
$psi.RedirectStandardOutput = $true
$psi.UseShellExecute = $false
$proc = [Diagnostics.Process]::Start($psi)
$out = [IO.BufferedStream]::new($proc.StandardOutput.BaseStream, 1MB)
$utf8 = [Text.UTF8Encoding]::new($false, $false)
$header = [IO.MemoryStream]::new()
$objects = 0
while ($true) {
    $header.SetLength(0)
    while (($b = $out.ReadByte()) -ne -1 -and $b -ne 10) { $header.WriteByte($b) }
    if ($b -eq -1) { break }
    $id, $type, $size = $utf8.GetString($header.ToArray()).Split(' ')
    $buf = [byte[]]::new([int]$size)
    $read = 0
    while ($read -lt $buf.Length) {
        $n = $out.Read($buf, $read, $buf.Length - $read)
        if ($n -le 0) { throw "git cat-file ended inside object $id" }
        $read += $n
    }
    [void]$out.ReadByte() # the LF after the content
    $objects++
    if ($type -eq 'commit') {
        Test-Text $utf8.GetString($buf) "commit $id"
    } elseif ($type -eq 'blob') {
        $paths = if ($pathsOf.ContainsKey($id)) { @($pathsOf[$id]) } else { @() }
        $label = if ($paths.Count) { "$($paths -join ', ') (blob $($id.Substring(0, 12)))" } else { "unreferenced blob $id" }
        Test-Content $buf $label
    }
}
$proc.WaitForExit()
if ($proc.ExitCode -ne 0) { throw "git cat-file failed in $Repo" }

$pack = (git -C $Repo count-objects -vH | Where-Object { $_ -like 'size-pack:*' }) -replace '^size-pack:\s*', ''
$unique = $findings | Sort-Object -Unique
foreach ($f in $unique) { Write-Output "  $f" }
Write-Output "Scanned $($allPaths.Count) paths and $objects objects; $(@($unique).Count) finding(s). Pack size: $pack"
if (@($unique).Count) { Write-Output 'FAIL'; exit 1 }
Write-Output 'PASS'
