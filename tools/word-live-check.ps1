#Requires -Version 7
<#
.SYNOPSIS
Checks the Word pane in the real Word on this computer, with made-up data and without any click.

.DESCRIPTION
Starts the debug build of the Word service over plain HTTP on a made-up Data root, registers the pane under an add-in
id of its own, and opens a made-up document that shows the pane. The pane runs the steps of word-live-check.js and
reports; the document is then saved, opened again and read again. In a second document citations are moved and
updated, in a third they are changed and put in other styles, and a made-up EndNote document is converted. All is judged
here.

It changes one thing outside its folder (a new one for each run, .scratch/word-live-check-<time>, removed at the end when
all checks pass, unless -Keep is given): its own value below
HKCU\Software\Microsoft\Office\16.0\WEF\Developer, removed at the end. It refuses to run while Word is open, closes only
its own document, and quits Word only when nothing else is open in it. It never touches the installed pane, the
certificate store, the User config or a real Data root.

Build first: `npm run build` in dashboard/web, then `cargo build`.

.EXAMPLE
pwsh tools/word-live-check.ps1
#>
param(
    [int]$Port = 7899,
    # For each opening of a document
    [int]$TimeoutSeconds = 120,
    # Keep the folder, with the documents and what the pane reported
    [switch]$Keep
)
$ErrorActionPreference = 'Stop'
# one that has ended may stay in the list for a while
function Get-Word { Get-Process WINWORD -ErrorAction SilentlyContinue | Where-Object { -not $_.HasExited } }
$repo = Split-Path $PSScriptRoot
$merlit = Join-Path $repo 'target/debug/merlit.exe'
$dir = Join-Path $repo ".scratch/word-live-check-$(Get-Date -Format yyyyMMdd-HHmmss)"
$developer = 'HKCU:\Software\Microsoft\Office\16.0\WEF\Developer'

if (Get-Word) { throw 'Word is open: close it first. Nothing was changed.' }
if ((Get-Process -Id $PID).SessionId -eq 0 -or -not [Environment]::UserInteractive) { throw 'no desktop to show Word on. Nothing was changed.' }
if (-not (Test-Path $merlit)) { throw "no debug build: $merlit" }
$winword = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\Winword.exe').'(default)'

# those of earlier runs; a Word that hangs on to a file of one does not stop this run
Get-ChildItem (Join-Path $repo '.scratch') -Directory -Filter 'word-live-check*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
$null = New-Item -ItemType Directory -Force $dir, "$dir/state", "$dir/config"
$report = "$dir/report.jsonl"

# ---- The made-up Data root and the steps ----
Copy-Item "$repo/tests/fixture" "$dir/base" -Recurse
Set-Content "$dir/base/references.bib" @'
@article{Gap_2001,
  author = {Gap, Ann},
  title = {A work with a gap},
  year = {2001},
}

@book{Roe_2005,
  author = {Roe, Richard},
  title = {A made-up handbook},
  publisher = {Press},
  year = {2005},
  note = {PRIVATE NOTE},
}
'@
Push-Location "$repo/dashboard/web"
try { npx --no-install rolldown ../../tools/word-live-check.js --file "$dir/steps.js" --log-level warn } finally { Pop-Location }
if ($LASTEXITCODE -ne 0) { throw 'the steps cannot be bundled' }

# ---- A document: it opens the pane by itself, and holds a citation of EndNote and one of a newer Merlit ----
function New-Document([string]$Path, [string]$Id, [string]$ForUpdate, [switch]$ToConvert) {
    $w = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
    $package = 'http://schemas.openxmlformats.org/package/2006/relationships'
    $office = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships'
    $text = { param($t) "<w:r><w:t xml:space=`"preserve`">$t</w:t></w:r>" }
    $field = { param($code, $bytes, $shown)
        # Word reads the data whole only with a line end behind it
        $data = [Convert]::ToBase64String($bytes, 'InsertLineBreaks') + "`r`n"
        "<w:r><w:fldChar w:fldCharType=`"begin`"><w:fldData xml:space=`"preserve`">$data</w:fldData></w:fldChar></w:r><w:r><w:instrText xml:space=`"preserve`"> ADDIN $code </w:instrText></w:r>" +
        "<w:r><w:fldChar w:fldCharType=`"separate`"/></w:r>$(& $text $shown)<w:r><w:fldChar w:fldCharType=`"end`"/></w:r>" }
    $endnote = [Text.Encoding]::UTF8.GetBytes('<EndNote><Cite><Author>Other</Author><Year>1999</Year><RecNum>1</RecNum><DisplayText>[1]</DisplayText></Cite></EndNote>')
    $newer = [Text.Encoding]::Unicode.GetBytes('{"version":2,"works":"elsewhere"}')
    $paragraphs = @(
        (& $text 'First paragraph.'),
        ((& $text 'Another tool ') + (& $field 'EN.CITE' $endnote '[1]')),
        ((& $text 'A newer Merlit ') + (& $field 'MERLIT.CITE' $newer '(Later, 2200)')),
        (& $text 'Before after.'),
        (& $text 'Formatted '),
        (& $text 'Row '),
        (& $text 'Last paragraph ')
    )
    if ($ForUpdate) {
        $paragraphs = @(
            (& $text $ForUpdate),
            ((& $text 'Another tool ') + (& $field 'EN.CITE' $endnote '[1]')),
            (& $text 'One '),
            (& $text 'Two '),
            (& $text 'Three '),
            (& $text 'Tail')
        )
    }
    if ($ToConvert) {
        # as EndNote writes them: a work that the library has, one that it has not, and that one with its author in the text
        $record = { param($type, $author, $title, $year, $more) "<record><ref-type name=`"$type`"/><contributors><authors><author>$author</author></authors></contributors><titles><title>$title</title></titles><dates><year>$year</year></dates>$more<research-notes>SECRET</research-notes></record>" }
        $cite = { param($attributes, $parts, $record, $shown) [Text.Encoding]::UTF8.GetBytes("<EndNote><Cite$attributes>$parts<DisplayText>$shown</DisplayText>$record</Cite></EndNote>") }
        $known = & $record 'Book' 'Roe, Richard' 'A made-up handbook' '2005'
        $new = & $record 'Journal Article' 'New, Ned' 'Fresh &amp; made up' '2011' '<periodical><full-title>Journal of Nothing</full-title></periodical><volume>7</volume><electronic-resource-num>10.1000/new.7</electronic-resource-num>'
        $mark = { param($type) "<w:r><w:fldChar w:fldCharType=`"$type`"/></w:r>" }
        $paragraphs = @(
            (& $text 'Convert check'),
            ((& $text 'Alpha ') + (& $field 'EN.CITE' (& $cite '' '<Prefix>see </Prefix><Pages>12</Pages>' $known '(see Roe 2005: 12)') '(see Roe 2005: 12)') + (& $text ' goes on.')),
            ((& $text 'Beta ') + (& $field 'EN.CITE' (& $cite '' '' $new '(New 2011)') '(New 2011)')),
            ((& $text 'Gamma ') + (& $field 'EN.CITE' (& $cite ' AuthorYear="1"' '' $new 'New (2011)') 'New (2011)')),
            ((& $mark 'begin') + '<w:r><w:instrText xml:space="preserve"> ADDIN EN.REFLIST </w:instrText></w:r>' + (& $mark 'separate') + (& $text 'New, N. 2011. Fresh, as EndNote writes it.')),
            (& $text 'Roe, R. 2005. Handbook, as EndNote writes it.'),
            (& $mark 'end'),
            (& $text 'Tail')
        )
    }
    $head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    $parts = [ordered]@{
        '[Content_Types].xml'                       = "$head<Types xmlns=`"http://schemas.openxmlformats.org/package/2006/content-types`"><Default Extension=`"rels`" ContentType=`"application/vnd.openxmlformats-package.relationships+xml`"/><Default Extension=`"xml`" ContentType=`"application/xml`"/><Override PartName=`"/word/document.xml`" ContentType=`"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml`"/><Override PartName=`"/word/webextensions/taskpanes.xml`" ContentType=`"application/vnd.ms-office.webextensiontaskpanes+xml`"/><Override PartName=`"/word/webextensions/webextension1.xml`" ContentType=`"application/vnd.ms-office.webextension+xml`"/></Types>"
        '_rels/.rels'                               = "$head<Relationships xmlns=`"$package`"><Relationship Id=`"rId1`" Type=`"$office/officeDocument`" Target=`"word/document.xml`"/><Relationship Id=`"rId2`" Type=`"http://schemas.microsoft.com/office/2011/relationships/webextensiontaskpanes`" Target=`"word/webextensions/taskpanes.xml`"/></Relationships>"
        'word/document.xml'                         = "$head<w:document $w><w:body>$(($paragraphs | ForEach-Object { "<w:p>$_</w:p>" }) -join '')</w:body></w:document>"
        'word/webextensions/taskpanes.xml'          = "$head<wetp:taskpanes xmlns:wetp=`"http://schemas.microsoft.com/office/webextensions/taskpanes/2010/11`"><wetp:taskpane dockstate=`"right`" visibility=`"1`" width=`"350`" row=`"4`"><wetp:webextensionref xmlns:r=`"$office`" r:id=`"rId1`"/></wetp:taskpane></wetp:taskpanes>"
        'word/webextensions/_rels/taskpanes.xml.rels' = "$head<Relationships xmlns=`"$package`"><Relationship Id=`"rId1`" Type=`"http://schemas.microsoft.com/office/2011/relationships/webextension`" Target=`"webextension1.xml`"/></Relationships>"
        'word/webextensions/webextension1.xml'      = "$head<we:webextension xmlns:we=`"http://schemas.microsoft.com/office/webextensions/webextension/2010/11`" id=`"{$($Id.ToUpper())}`"><we:reference id=`"$Id`" version=`"1.0.0.0`" store=`"developer`" storeType=`"Registry`"/><we:alternateReferences/><we:properties><we:property name=`"Office.AutoShowTaskpaneWithDocument`" value=`"true`"/></we:properties><we:bindings/></we:webextension>"
    }
    $zip = [IO.Compression.ZipFile]::Open($Path, 'Create')
    try {
        foreach ($name in $parts.Keys) {
            $writer = [IO.StreamWriter]::new($zip.CreateEntry($name).Open())
            try { $writer.Write($parts[$name]) } finally { $writer.Dispose() }
        }
    } finally { $zip.Dispose() }
}

# Word leaves the pane out of a copy. Put in the one of `$From`, as if the user had opened it there
function Add-Pane([string]$Path, [string]$From) {
    $source = [IO.Compression.ZipFile]::OpenRead($From)
    $zip = [IO.Compression.ZipFile]::Open($Path, 'Update')
    try {
        $read = { param($archive, $name) $reader = [IO.StreamReader]::new($archive.GetEntry($name).Open()); try { $reader.ReadToEnd() } finally { $reader.Dispose() } }
        $write = { param($name, $text) $zip.GetEntry($name)?.Delete(); $writer = [IO.StreamWriter]::new($zip.CreateEntry($name).Open()); try { $writer.Write($text) } finally { $writer.Dispose() } }
        foreach ($entry in $source.Entries | Where-Object { $_.FullName -like '*webextensions*' }) { & $write $entry.FullName (& $read $source $entry.FullName) }
        foreach ($name in '[Content_Types].xml', '_rels/.rels') {
            # the lines of the pane, under an id of their own
            $lines = ([regex]::Matches((& $read $source $name), '<(Override|Relationship) [^>]*webextension[^>]*>').Value -join '').Replace('rId2', 'rIdPane')
            & $write $name ((& $read $zip $name) -replace '</(Types|Relationships)>$', "$lines</`$1>")
        }
    } finally { $zip.Dispose(); $source.Dispose() }
}

# ---- What the steps report ----
function Wait-Report([string]$What) {
    $end = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $end) {
        if ((Test-Path $report) -and (Select-String -Path $report -Pattern '"name":"done"' -Quiet)) {
            $steps = @{}
            foreach ($line in Get-Content $report) { $step = $line | ConvertFrom-Json; $steps[$step.name] = $step.value }
            Move-Item $report "$dir/report-$What.jsonl"
            return $steps
        }
        Start-Sleep -Milliseconds 500
    }
    throw "the pane did not finish in $TimeoutSeconds s ($What); see $dir"
}
$script:wrong = 0
function Confirm-That([string]$What, [bool]$Holds, $Seen) {
    Write-Host "$($Holds ? 'ok    ' : 'FAILED') $What"
    if (-not $Holds) { $script:wrong++; Write-Host "       $($Seen | ConvertTo-Json -Depth 8 -Compress)" }
}

# Whether the ribbon of Word shows a group of this name. The pane itself is not part of the ribbon
function Test-Ribbon([string]$Group) {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $is = { param($property, $value) [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::$property, $value) }
    $wanted = [Windows.Automation.AndCondition]::new((& $is 'NameProperty' $Group), (& $is 'ClassNameProperty' 'NetUIChunk'))
    foreach ($process in Get-Word) {
        foreach ($window in [Windows.Automation.AutomationElement]::RootElement.FindAll('Children', (& $is 'ProcessIdProperty' $process.Id))) {
            if ($window.FindFirst('Descendants', $wanted)) { return $true }
        }
    }
    $false
}

# Close our document, and Word when nothing else is open in it
function Close-Word {
    $script:doc.Close(0)
    $script:doc = $null
    foreach ($recent in @($script:word.RecentFiles)) { if ($recent.Name -like 'live-check*.docx') { $recent.Delete() } }
    if ($script:word.Documents.Count -eq 0) { $script:word.Quit(0) }
    $script:word = $null
    foreach ($used in 'between', 'runs', 'font', 'recent') { Set-Variable $used $null -Scope Script }
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()
}
function Wait-WordEnd {
    $end = (Get-Date).AddSeconds(30)
    while (Get-Word) {
        if ((Get-Date) -gt $end) { throw 'Word does not end' }
        Start-Sleep -Milliseconds 500
    }
}

$service = $word = $doc = $value = $null
$keyWasThere = Test-Path $developer
try {
    # below `merlit word serve`, only these folders: never the real User config and state folder
    $env:MERLIT_CONFIG_DIR = "$dir/config"
    $env:MERLIT_STATE_DIR = "$dir/state"
    $arguments = @('--data', "`"$dir/base`"", 'word', 'serve', '--http', '--port', $Port, '--check', "`"$dir`"")
    $service = Start-Process $merlit $arguments -PassThru -WindowStyle Hidden -RedirectStandardOutput "$dir/service.log" -RedirectStandardError "$dir/service.err"
    $origin = "http://localhost:$Port"
    for ($i = 0; ; $i++) {
        try { $null = Invoke-RestMethod "$origin/api/health" -Headers @{ Origin = $origin } -TimeoutSec 2; break }
        catch { if ($i -ge 20 -or $service.HasExited) { throw "the service does not answer: $(Get-Content "$dir/service.err" -Raw)" }; Start-Sleep -Milliseconds 500 }
    }
    $id = ([xml](Get-Content "$dir/manifest.xml" -Raw)).OfficeApp.Id
    $path = (Join-Path $dir 'live-check.docx').Replace('/', '\')
    New-Document $path $id

    if (-not $keyWasThere) { $null = New-Item $developer }
    $null = New-ItemProperty $developer -Name $id -Value ("$dir\manifest.xml".Replace('/', '\'))
    $value = $id

    $null = Start-Process $winword "/q `"$path`""
    $first = Wait-Report 'first'
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    $word.DisplayAlerts = 0

    Confirm-That 'the pane works behind the guard' ($first.pane.ok -and $first.pane.value.library) $first.pane
    Confirm-That 'data of a newer Merlit is told' ($first.pane.value.count -eq 1 -and $first.pane.value.notice -match 'newer version of Merlit') $first.pane
    $two = $first['two works in the text']
    Confirm-That 'two works are inserted as one citation' ($two.ok -and $two.value.said -match '^Citation inserted') $two
    Confirm-That 'beside a citation of a newer Merlit nothing is renumbered, and the reason is told' ($two.value.said -match 'not updated: A newer version of Merlit') $two
    Confirm-That 'a missing detail is told' (-not $two.value.missing[0] -and $two.value.missing[1] -match 'journal') $two
    Confirm-That 'a citation is inserted in a footnote' ($first['one work in a footnote'].value -match '^Citation inserted') $first['one work in a footnote']
    Confirm-That 'nothing is inserted inside a citation of another tool' ($first['inside a citation of another tool'].value -match 'inside another citation') $first['inside a citation of another tool']
    $edge = $first['at the edge of a citation of another tool']
    Confirm-That 'a citation goes behind the one of another tool' ($edge.value -match '^Citation inserted' -and $doc.Paragraphs.Item(2).Range.Text -eq "Another tool [1](Gap, 2001)`r" -and $doc.Paragraphs.Item(2).Range.Fields.Item(1).Result.Text -eq '[1]') $edge
    Confirm-That 'nothing is inserted in a header' ($first['in a header'].value -match 'header') $first['in a header']
    Confirm-That 'a citation is inserted between two words' ($first['one work between two words'].value -match '^Citation inserted') $first['one work between two words']
    $row = $first['two citations in a row']
    Confirm-That 'an insert that fails leaves nothing behind' ($first['an insert that fails'].value -eq 'Last paragraph  0') $first['an insert that fails']
    Confirm-That 'a second citation follows the first' (@($row.value -match '^Citation inserted').Count -eq 2) $row

    # typing goes on behind the citation, not in it
    $word.Selection.TypeText(' typed')
    $between = $doc.Paragraphs.Item(4).Range
    Confirm-That 'typing goes on after the citation' ($between.Fields.Count -eq 1 -and $between.Fields.Item(1).Result.Text -eq '(Roe, 2005)' -and $between.Text -match 'typed after\.') $between.Text
    $runs = $doc.Paragraphs.Item(5).Range.Fields.Item(1).Result
    $look = foreach ($at in 2, 5, 12) { $font = $runs.Characters.Item($at).Font; "$($font.Superscript)/$($font.Italic)" }
    Confirm-That 'each run has its own formatting' ($runs.Text -eq 'up plain slanted' -and ($look -join ' ') -eq '-1/0 0/0 0/-1') @($runs.Text, $look)

    $expected = '(Roe, 2005)', '(Gap, 2001)', 'newer', '(Roe, 2005)', 'up plain slanted', '(Roe, 2005)', '(Gap, 2001)', '(Gap, 2001; see Testauthor & Example, 2099, p. 3)'
    $order = { param($steps) @($steps.citations.value | ForEach-Object { $_ -is [string] ? $_ : $_.text }) }
    $seen = & $order $first
    Confirm-That 'the citations are in document order, the footnote first' (($seen -join '|') -eq ($expected -join '|')) $first.citations

    # a document shows its pane by itself when Word starts with it, not when a program opens it
    $doc.Save()
    Close-Word
    Wait-WordEnd
    $null = Start-Process $winword "/q `"$path`""
    $again = Wait-Report 'again'
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    Confirm-That 'after saving and opening again the data is the same' ((ConvertTo-Json $again.citations -Depth 9) -eq (ConvertTo-Json $first.citations -Depth 9)) $again.citations
    Confirm-That 'and so is the visible text, also that of the other tool' (($again.visible.value -join '|') -eq ($first.visible.value -join '|') -and $again.visible.value -contains '[1]' -and $again.visible.value -contains '(Later, 2200)') @($first.visible, $again.visible)

    # ---- Updating, in a document of its own ----
    Close-Word
    Wait-WordEnd
    $path = (Join-Path $dir 'live-check-update.docx').Replace('/', '\')
    New-Document $path $id -ForUpdate 'Update check'
    $null = Start-Process $winword "/q `"$path`""
    $update = Wait-Report 'update'
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    $word.DisplayAlerts = 0

    $made = $update['three citations and a bibliography']
    $said = @($made.value.said)
    Confirm-That 'a bibliography is made on request, once, and not in a note' ($made.ok -and $said[3] -match 'not in a note' -and $said[4] -eq 'Bibliography inserted.' -and $said[5] -match 'already has' -and $said[6] -eq 'The document is up to date.') $made
    Confirm-That 'it lists the three works with a hanging indent' (@($made.value.bibliographies).Count -eq 1 -and @($made.value.bibliographies[0]).Count -eq 3 -and -not (@($made.value.forms) -ne '36 -36 Normal')) $made
    $numbers = $update.numbers
    $titles = { param($step) (@($step.value.bibliographies[0]) | ForEach-Object { $_ -match 'handbook' ? 'Roe' : $_ -match 'gap' ? 'Gap' : 'Testauthor' }) -join ' ' }
    Confirm-That 'another style is written, and then nothing is left to write' (($numbers.value.texts -join '') -eq '[1][2][3]' -and $numbers.value.changed -and -not $numbers.value.again -and (& $titles $numbers) -eq 'Roe Gap Testauthor') $numbers
    $moved = $update['a moved citation']
    Confirm-That 'a moved citation is renumbered, the footnote last' (($moved.value.before -join '') -eq '[2][1][3]' -and ($moved.value.texts -join '') -eq '[1][2][3]' -and (& $titles $moved) -eq 'Gap Roe Testauthor') $moved
    $undone = $update['one step to undo']
    Confirm-That 'an update is one step to undo' (($undone.value[0] -join '') -eq '[2][1][3]' -and ($undone.value[1] -join '') -eq '[1][2][3]') $undone
    $half = $update['a write that fails half-way']
    Confirm-That 'a write that fails half-way leaves the document as it was' ($half.ok -and $half.value.half -and $half.value.same -and -not ('Off 0', 'Off 2', 'TrackAll 0', 'TrackAll 2' | Where-Object { $half.value.$_.why -match 'did not fail|could not' -or -not $half.value.$_.whole -or @($half.value.$_.marked).Count -ne 1 })) $half
    $kept = $update['the paragraphs of the bibliography']
    Confirm-That 'the paragraphs of the bibliography keep what the user gave them' (($kept.value.forms -join ' ') -eq '33 #FF0000 33 #FF0000 33 #FF0000' -and (& $titles $kept) -eq 'Roe Gap Testauthor') $kept
    $tracked = $update['track changes']
    Confirm-That 'an update marks no change' ($tracked.ok -and @($tracked.value.before).Count -eq @($tracked.value.after).Count -and $tracked.value.after[0] -eq 'TrackAll' -and ($tracked.value.texts -join '') -eq '[1][2][3][1]' -and $tracked.value.notes -match 'Track changes is on') $tracked
    Confirm-That 'a rejected citation is gone whole' (($tracked.value.rejected -join '') -eq '[1][2][3]' -and $tracked.value.tail -eq 'Tail') $tracked
    $hand = $update['a text changed by hand']
    Confirm-That 'a text changed by hand stays and is told' ($hand.value.byHand[1] -eq '[mine]' -and $hand.value.notice -match 'changed by hand: 1 citation' -and ($hand.value.texts -join '') -eq '[1][2][3]') $hand
    Confirm-That 'nothing is inserted in the bibliography' ($update['in the bibliography'].value -match 'is in the bibliography') $update['in the bibliography']
    $gone = $update['a deleted bibliography']
    Confirm-That 'a deleted bibliography does not come back by itself' ($gone.ok -and @($gone.value.gone).Count -eq 0 -and @($gone.value.bibliographies).Count -eq 1) $gone
    $grown = $update['works that come and go']
    Confirm-That 'works come into the bibliography and go from it, each with its formatting' ($grown.ok -and @($grown.value.wrong).Count -eq 0 -and (& $titles $grown) -eq (& $titles $gone)) $grown
    $many = $update['three hundred citations']
    Confirm-That 'three hundred citations are numbered' ($many.ok -and @($many.value.seen).Count -eq 5 -and -not ($many.value.seen | Where-Object { $_[0] -ne 303 -or -not $_[3] -or $_[4] -ne 303 })) $many
    Write-Host "       in ms: $($many.value.ms | ConvertTo-Json -Compress)"
    Confirm-That 'the citation of another tool is as it was' ($update.visible.value -contains '[1]' -and $doc.Paragraphs.Item(2).Range.Text -eq "Another tool [1]`r") $doc.Paragraphs.Item(2).Range.Text

    # ---- Editing and styles, in a document of its own ----
    Close-Word
    Wait-WordEnd
    $path = (Join-Path $dir 'live-check-styles.docx').Replace('/', '\')
    New-Document $path $id -ForUpdate 'Update styles'
    $null = Start-Process $winword "/q `"$path`""
    $styles = Wait-Report 'styles'
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    $word.DisplayAlerts = 0

    $behind = $styles['behind a citation']
    Confirm-That 'behind a citation the form stays free for a new one' ($behind.ok -and -not ($behind.value.after -ne $false) -and ($behind.value.texts -join '') -eq '(Roe, 2005)(Gap, 2001)(Testauthor & Example, 2099)') $behind
    $edit = $styles['a changed citation']
    Confirm-That 'the cursor in a citation shows it in the form' ($edit.ok -and ($edit.value.had.keys -join ' ') -eq 'Roe_2005' -and $edit.value.had.title -and $edit.value.had.save) $edit
    Confirm-That 'changes are kept when the cursor leaves, and reach that citation only' (($edit.value.order -join ' ') -eq 'Gap_2001 Roe_2005' -and $edit.value.stays -eq 'Gap_2001,Roe_2005,true' -and $edit.value.said -match '^Citation changed' -and @($edit.value.changed).Count -eq 1 -and $edit.value.changed -match '^One .*see Gap, 2001, p\. 7.*2005') $edit
    Confirm-That 'a citation in a footnote is changed, and a changed one again' ($edit.value.saidNote -match '^Citation changed' -and ($edit.value.again -join ' ') -eq '7 see True' -and ($edit.value.texts -join '') -eq '(Roe, 2005)(Gap, 2001)(Testauthor & Example, 2099, p. 3)') $edit
    $s = $styles.styles
    # text, italic and superscript: the second citation is italic by the user; the third is the one in the footnote
    $apa = '(Roe, 2005) 00|(Gap, 2001) 10|(Testauthor & Example, 2099, p. 3) 00'
    $shown = { param($step) $step.citations -join '|' }
    $forms = { param($step) (@($step.entries | ForEach-Object { $_ -replace '^.* (\d\d) (\S+ \S+)$', '$1 $2' }) | Sort-Object -Unique) -join '|' }
    Confirm-That 'Nature raises the numbers, and the italic of the user stays' ($s.ok -and (& $shown $s.value.'1 nature') -match '^1 01\|2 11\|3\S* 01$' -and (& $shown $s.value.'3 nature') -eq (& $shown $s.value.'1 nature')) $s
    Confirm-That 'back in APA nothing of it is left' ((& $shown $s.value.start) -eq $apa -and (& $shown $s.value.'2 apa') -eq $apa -and (& $shown $s.value.'5 apa') -eq $apa -and ($s.value.'5 apa'.entries -join '|') -eq ($s.value.start.entries -join '|') -and $s.value.'5 apa'.style -eq 'apa') $s
    Confirm-That 'numbers in brackets are not raised' ((& $shown $s.value.'4 ieee') -match '^\[1\] 00\|\[2\] 10\|\[3[^|]* 00$') $s
    $mine = $styles['a style of the user']
    Confirm-That 'a CSL file is added under a safe name, and a bad one refused with the reason' ($mine.ok -and $mine.value.bad -match 'not added: bad.csl cannot be used' -and $mine.value.added -match 'Added All italic' -and ($mine.value.ids -join ' ') -eq 'My-italic.csl' -and ((Get-ChildItem "$dir/base/styles" -Force).Name -join ' ') -eq 'My-italic.csl none.csl') $mine
    Confirm-That 'what a style makes italic as a whole is not the italic of the user' ((& $forms $mine.value.italic) -eq '10 0 0' -and -not ($mine.value.italic.citations -notmatch ' 10$') -and $mine.value.lines -eq 3 -and (& $shown $mine.value.back) -eq $apa -and ($mine.value.back.entries -join '|') -eq ($s.value.start.entries -join '|')) $mine
    Confirm-That 'a style without a bibliography empties it, and the next one fills it' ($mine.value.saidBare -match 'no bibliography' -and (@($mine.value.empty) | ConvertTo-Json -Compress -Depth 4) -match '^\[+""\]+$') $mine
    $undone = $styles['undo of a style']
    Confirm-That 'after undoing a style an update puts the document in order' ($undone.ok -and ($undone.value.undone[0][0, 1] -join '') -eq ($edit.value.texts[0, 1] -join '') -and $undone.value.after[1] -eq 'nature' -and (& $shown $undone.value.fonts) -eq $apa) $undone
    $hand = $styles['a hand edit']
    Confirm-That 'a hand edit is asked about, and nothing is written' ($hand.ok -and $hand.value.ask -match 'In the document: \(my words\)\s*Merlit would write: \(Roe, 2005\)' -and $hand.value.untouched[0] -eq '(my words)') $hand
    Confirm-That 'a kept text is told, not asked about again and not renumbered' (($hand.value.kept.notice -join ' ') -match 'own text is kept in 1 citation' -and -not $hand.value.kept.asked -and -not $hand.value.kept.again -and ($hand.value.kept.texts[0, 1] -join '') -eq '(my words)[2]') $hand
    Confirm-That 'saved in the pane or replaced, Merlit writes it again' ($hand.value.kept.told -match 'Saving replaces' -and $hand.value.saved[0] -eq '(Roe, 2005)' -and $hand.value.replaced[0] -eq '(Roe, 2005)' -and -not $hand.value.notices) $hand
    $far = $styles['a work from elsewhere']
    Confirm-That 'a work that only the document has is offered and added' ($far.ok -and $far.value.offered -match 'From Elsewhere' -and $far.value.said -match 'now in the references' -and -not $far.value.after -and (Get-Content "$dir/base/references.bib" -Raw) -match '@article\{Far_1999,') $far
    $auto = $styles['automatic updating off']
    Confirm-That 'with automatic updating off only the new citation is written' ($auto.ok -and $auto.value.said -match 'Click Update' -and $auto.value.one.texts[0] -eq '[1]' -and ($auto.value.one.texts[1..4] -join '') -eq ($auto.value.before.texts -join '') -and (($auto.value.one.bibliographies | ConvertTo-Json) -eq ($auto.value.before.bibliographies | ConvertTo-Json)) -and ($auto.value.all.texts[0..2] -join '') -eq '[1][2][3]') $auto
    $beside = $styles['beside a citation']
    $b = $beside.value
    Confirm-That 'works inserted one after the other make one citation, each once' ($beside.ok -and -not (@($b.texts[0..3] | ForEach-Object { $_[1] }) -ne ($b.before[1] + 1)) -and ($b.works -join ' ') -eq 'Roe_2005 Gap_2001 Testauthor_2099' -and $b.texts[2][0] -eq $b.texts[1][0] -and $b.said[1] -match '^Added to the citation' -and $b.said[2] -match '^This work is already' -and $b.texts[3][0] -match 'beside \[\d+–\d+\]$' -and -not (@($b.texts[0..3] | ForEach-Object { $_[2] }) -ne $false)) $beside
    Confirm-That 'right before a citation too, in a note too, but not behind a space' (($b.first -join ' ') -eq 'Far_1999 Roe_2005 Gap_2001 Testauthor_2099' -and $b.texts[5][1] -eq ($b.before[1] + 2) -and $b.texts[5][0] -match '\] \[\d+\]$' -and $b.note[0] -match 'Beside \[\d+, \d+\]$' -and $b.note[1] -eq 1) $beside
    Confirm-That 'Update joins citations that touch, each work once, in one step to undo, but not over a paragraph' ($b.row[0][1] -eq ($b.before[1] + 4) -and $b.row[1][1] -eq ($b.before[1] + 1) -and $b.row[1][0] -match '[^\]]\[\d+–\d+\]$' -and $b.row[1][2] -match '^\[\d+\]$' -and ($b.row[2] -join '|') -eq ($b.row[0] -join '|') -and ($b.row[3] -join '|') -eq ($b.row[1] -join '|')) $b.row
    $turns = $styles['a write that fails in a note']
    Confirm-That 'a write that fails behind a note leaves text, notes, bibliography and settings as they were' ($turns.ok -and $turns.value.whole -and $turns.value.looks -and -not ($turns.value.why -match 'did not fail|could not')) $turns
    Confirm-That 'the citation of another tool is as it was here too' ($doc.Paragraphs.Item(2).Range.Text -eq "Another tool [1]`r") $doc.Paragraphs.Item(2).Range.Text
    $doc.Save()
    Close-Word
    Wait-WordEnd
    $null = Start-Process $winword "/q `"$path`""
    $missing = (Wait-Report 'missing')['a missing style']
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    $word.DisplayAlerts = 0
    Confirm-That 'the settings are in the saved document' ($missing.ok -and $missing.value.style -eq '../gone.csl' -and -not $missing.value.off.automatic) $missing
    Confirm-That 'a style that is missing is asked for, and nothing can be done before' ($missing.value.told -match 'not in this library' -and $missing.value.off.update -and $missing.value.off.insert -and $missing.value.off.chosen -eq '' -and $missing.value.before[0] -eq '[1]') $missing
    Confirm-That 'another one puts the document in order' (-not ($missing.value.after -notmatch '^\(') -and $missing.value.settings.style -eq 'apa' -and -not $missing.value.still) $missing

    # ---- Converting an EndNote document ----
    Close-Word
    Wait-WordEnd
    $path = (Join-Path $dir 'live-check-endnote.docx').Replace('/', '\')
    New-Document $path $id -ToConvert
    $null = Start-Process $winword "/q `"$path`""
    $convert = Wait-Report 'convert'
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    $word.DisplayAlerts = 0

    Write-Host "       EndNote's add-in in this Word: $(($word.COMAddIns | Where-Object ProgID -like 'EndNote*' | ForEach-Object { $_.Connect ? 'loaded' : 'not loaded' }) ?? 'none')"
    $seen = $convert['a preview']
    Confirm-That 'the preview names the works and every detail to add' ($seen.ok -and $seen.value.count -eq '3' -and ($seen.value.matched -join ' ') -eq 'Roe_2005' -and $seen.value.new -match 'New_2011.*title: Fresh & made up.*author: New, Ned.*year: 2011.*journal: Journal of Nothing.*volume: 7.*doi: 10\.1000/new\.7' -and $seen.value.new -notmatch 'SECRET') $seen
    Confirm-That 'it tells which texts Update will ask about, and that nothing is left' (($seen.value.asks -join '|') -eq 'New (2011)' -and $seen.value.left -eq 0 -and -not $seen.value.kept) $seen
    Confirm-That 'a cancelled preview adds nothing' ($seen.value.cancelled -and $seen.value.found -eq 0) $seen
    Write-Host "       the file Word gave: $($seen.value.size) bytes"
    $late = $convert['a library that changed']
    Confirm-That 'a library that changed since the preview stops the conversion' ($late.ok -and $late.value.said -match 'changed since the preview. Nothing was added' -and $late.value.found -eq 0 -and $late.value.gone) $late
    $done = $convert['a conversion']
    Confirm-That 'a confirmed one says what it did and what to do next' ($done.ok -and $done.value.said -match 'open in a new window.*1 new work is in the references.*click Update') $done
    $refs = Get-Content "$dir/base/references.bib" -Raw
    Confirm-That 'the new work is in the Listed references, once' (([regex]::Matches($refs, 'Fresh').Count) -eq 1 -and $refs -match '@article\{New_2011a,' -and $refs -notmatch 'SECRET') $refs
    Confirm-That 'the original is unchanged' ($done.value.same -and -not ($doc.Fields | Where-Object { $_.Code.Text -match 'MERLIT' }) -and $doc.FullName -eq $path) $done
    $copies = @($word.Documents | Where-Object { $_.FullName -ne $path })
    $copy = $copies[0]
    $codes = @($copy.Fields | ForEach-Object { $_.Code.Text.Trim() })
    Confirm-That 'the copy is open, not saved, with Merlit citations that look as before' ($copies.Count -eq 1 -and -not $copy.Path -and ($codes -join '|') -eq 'ADDIN MERLIT.CITE|ADDIN MERLIT.CITE|ADDIN MERLIT.CITE' -and (@($copy.Fields | ForEach-Object { $_.Result.Text }) -join '|') -eq '(see Roe 2005: 12)|(New 2011)|New (2011)' -and $copy.InlineShapes.Count -eq 1) @($copies.Count, $codes, $copy.Path)
    $original = $path
    $path = (Join-Path $dir 'live-check-converted.docx').Replace('/', '\')
    if ($copy) { $copy.SaveAs2($path, 16); $copy.Close(0) }
    $copy = $copies = $null
    Close-Word
    Wait-WordEnd
    Add-Pane $path $original
    $null = Start-Process $winword "/q `"$path`""
    $converted = (Wait-Report 'converted')['a converted document']
    $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
    $word = $doc.Application
    $word.DisplayAlerts = 0
    Confirm-That 'the pane of the copy says what to do' ($converted.ok -and $converted.value.notice -match 'before Merlit converted them.*click Update' -and $converted.value.count -eq '3') $converted
    Confirm-That 'Update writes the citations, pages and prefixes kept, and asks about the one in another form' (($converted.value.updated.texts -join '|') -eq '(see Roe, 2005, p. 12)|(New, 2011)|New (2011)' -and $converted.value.ask -match 'New \(2011\)\s*Merlit would write: \(New, 2011\)') $converted
    Confirm-That 'the list of EndNote is now the bibliography of Merlit, at its place' (@($converted.value.updated.bibliographies).Count -eq 1 -and ($converted.value.updated.bibliographies[0] -join '|') -match '^New, N\. \(2011\)\. Fresh.*\|Roe, R\. \(2005\)' -and $converted.value.lines[-3] -match '^Roe' -and $doc.Content.Text -notmatch 'as EndNote writes it') $converted
    Confirm-That 'nothing more is asked or told after the answer' ($converted.value.replaced.texts[2] -eq '(New, 2011)' -and -not $converted.value.notices -and -not $converted.value.unknown) $converted

    $asked = Get-Content "$dir/requests.log"
    Confirm-That 'the guard refused nothing of Word' (-not ($asked -match '^403')) @($asked -match '^403')
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) {
        Write-Host 'not run: the button (the screen is locked, so Word draws no ribbon)'
    } else {
        Confirm-That 'the ribbon has the Merlit button while the pane is open' (Test-Ribbon 'Merlit') 'no such group on the Home tab'
    }
    # Word asks for the icons over HTTPS only; from this service, plain HTTP, it shows a generic one
    Write-Host 'not run: the icon of the button (look at it in an installed Merlit)'
} finally {
    $problems = @()
    try {
        # when the check failed early, Word may still hold the document
        if (-not $doc -and (Get-Word) -and $path) {
            $doc = [Runtime.InteropServices.Marshal]::BindToMoniker($path)
        }
        if ($doc) {
            $word ??= $doc.Application
            Close-Word
        }
    } catch { $problems += "Word may still show the document of the check ($_)" }
    if ($value) { Remove-ItemProperty $developer -Name $value }
    if (-not $keyWasThere -and (Test-Path $developer) -and -not (Get-Item $developer).ValueCount -and -not (Get-Item $developer).SubKeyCount) { Remove-Item $developer }
    if ($service -and -not $service.HasExited) { Stop-Process -Id $service.Id }
    $problems | ForEach-Object { Write-Warning $_ }
}
if ($script:wrong) { Write-Host "$($script:wrong) checks failed; see $dir"; exit 1 }
Write-Host 'All checks passed'
if (-not $Keep) { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
