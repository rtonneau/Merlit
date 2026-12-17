# Install Merlit

Merlit is an app for Windows and macOS: the Dashboard in a window of its own, started from the Merlit icon.
It is one program, `merlit`, which also holds the commands and can serve the Dashboard to a browser
(`merlit dashboard`). Each release on
[GitHub Releases](https://github.com/rtonneau/Merlit/releases) has ready-made builds for Windows (x64) and
macOS (Intel and Apple silicon). You need neither Rust nor Node.js to install them.

## 1. Install `merlit`

### Windows

In PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/rtonneau/Merlit/releases/latest/download/merlit-installer.ps1 | iex"
```

### macOS

In Terminal:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/rtonneau/Merlit/releases/latest/download/merlit-installer.sh | sh
```

Both installers put `merlit` in `~/.cargo/bin` (`%USERPROFILE%\.cargo\bin` on Windows) and add that
folder to your `PATH`. They make no icon: open a new terminal afterwards, check the program, then run
`merlit setup`, which adds the Merlit icon and asks for the [library folder](#2-choose-the-library-folder):

```bash
merlit --version
merlit setup
```

`latest` is the newest full release. To install a pre-release (such as `v0.5.0-rc.1`), replace
`latest/download` in the command with `download/<tag>`, for example `download/v0.5.0-rc.1`.

### Windows, with the MSI instead

Download `merlit-x86_64-pc-windows-msvc.msi` from the release page and run it. It installs `merlit` in
`Program Files\merlit\bin`, puts it on `PATH`, adds **Merlit** to the Start menu of every user, and shows up
as **merlit** in **Settings > Apps**, where you can uninstall it.

The **Finish** button of the last page opens a window to choose the [library folder](#2-choose-the-library-folder),
on an upgrade too. It starts from the folder set now, if any. Cancelling it keeps the current setting, and
`merlit` stays installed whatever you choose.

The program is installed for every user of the PC, but the library folder is a setting of one user: the one
who started the MSI, even when an administrator's password was typed for it. Any other Windows user runs
`merlit setup` once.

A silent install asks nothing and keeps the current setting. To set the folder too, give its full path as
`MERLITDATA`, from a terminal opened as administrator:

```powershell
$p = Start-Process msiexec.exe -Wait -PassThru -ArgumentList '/i merlit-x86_64-pc-windows-msvc.msi /qn /l*v merlit-install.log MERLITDATA="D:\My library"'
$p.ExitCode    # 0 when installed
```

The folder must be missing, empty or already a Data root, and it is set for the account that runs the command.
With any other folder the install fails (exit code 1603) and is rolled back, the folder and the setting stay as
they were, and the log says why. Keep the single quotes: PowerShell would otherwise move the double quotes and
msiexec would refuse the command. `/qb` and `/passive` work as `/qn` does. With the full wizard (none of the
three), the last page uses the folder of `MERLITDATA` when you click
**Finish**, without asking; there a refused folder is reported, changes nothing, and `merlit` stays installed.

> [!NOTE]
> The MSI is not code-signed, so Windows SmartScreen may show "Windows protected your PC". Click
> **More info**, then **Run anyway**. The one-line PowerShell installer above does not trigger this.

### The macOS Gatekeeper note

The macOS builds are not notarized. The one-line installer downloads with `curl`, which Gatekeeper does
not block. If you instead download a `.tar.xz` archive in a browser and macOS refuses to run `merlit`
("cannot be opened because the developer cannot be verified"), clear the quarantine flag once:

```bash
xattr -d com.apple.quarantine /path/to/merlit
```

or allow it in **System Settings > Privacy & Security** (**Open Anyway**).

## 2. Choose the library folder

The MSI asks for the library folder (the Data root); the one-line installers do not. After one of these, which
also leave the icon to this command, or to change the folder later, run:

```bash
merlit setup
```

A window opens (typed questions on a machine without a desktop). A missing or empty folder becomes a Data
root, an existing Data root is used as it is, and a folder that holds other files is never changed: setup
offers its `Merlit-data` subfolder. Cancelling keeps the previous setting. `merlit setup --data <path>`
asks nothing. The sections below say more about the Data root.

`merlit setup` also makes the Merlit icon of the copy that runs it: **Merlit** in your Start menu on Windows,
`Merlit.app` in the `Applications` folder of your home folder on macOS (not signed either). Running it again
replaces that icon. For the MSI's copy it makes none, since the MSI has its own.

## 3. Check the setup

```bash
merlit doctor
```

It prints one line per check (`ok`, `warn` or `fail`): the `merlit` version and path, the Data root, the
state folder, the `claude` CLI and the API keys (set or not, never their values). Each line that is not
`ok` names the command or link that fixes it. Run it again after each step below.

## 4. Make a Data root by hand

The papers, cards and the instructions of the content agents live in a **Data root**, a plain folder
outside git. Make one in a missing or empty folder:

```bash
merlit data init <path-to-data-root>
```

To use a Data root that already exists (for example one synced from another machine):

```bash
merlit settings set-data <path-to-data-root>
```

## 5. Install Claude Code

Batches and the content agents (ingesting papers, reviewing drafts) run Claude Code, the `claude`
command. Follow the [Claude Code setup guide](https://docs.claude.com/en/docs/claude-code/setup), then
sign in by running `claude` once. `merlit doctor` shows the version it finds.

## 6. Set the API keys

All keys are optional; each one turns on a feature. `merlit apikeys status` shows which are set.

| Key | Used by | How to set it |
|---|---|---|
| Mistral API key | `merlit ocr` (PDF to Markdown) | set `MISTRAL_API_KEY`, or store it in the OS keyring with `python -m keyring set mistral api_key` |
| OpenAlex API key | metadata look-ups | `merlit apikeys set openalex` (prompts for the value), or set `OPENALEX_API_KEY` |
| Crossref Metadata Plus token | Crossref look-ups | `merlit apikeys set crossref`, or set `CROSSREF_PLUS_TOKEN` |

`merlit apikeys set` keeps the key in the OS keyring (Windows Credential Manager, macOS Keychain), never
in a file.

## 7. Start Merlit

Click the **Merlit** icon, or run:

```bash
merlit app
```

The Dashboard opens in its own window. With no library folder set, the window of `merlit setup` comes first.

- There is one window: starting Merlit again brings it to the front.
- Closing the window ends Merlit. It asks first when you typed something that is not saved, or when a Batch or an
  Ingest run is active (the run continues without the window).
- It uses port 7878. If another program holds that port, a message says so: start with another one,
  `merlit app --port 8000`. If `merlit dashboard` already serves the same library, the window shows that Dashboard,
  which goes on after you close the window.
- On Windows the window needs the Microsoft Edge WebView2 Runtime, which Windows 11 has. If it is missing, Merlit
  says so: install it from [Microsoft's page](https://developer.microsoft.com/microsoft-edge/webview2/).

To use a browser instead, or on a system other than Windows and macOS:

```bash
merlit dashboard    # http://127.0.0.1:7878
```

## 8. Cite in Word (Windows)

Merlit can add a pane to Word. With it you insert citations of your papers and references in a document, and Merlit writes
the bibliography and keeps the numbers in order.

You need desktop Word for Windows, in a recent version of Microsoft 365. There is no pane in Word for Mac or Word on the web.
You do not need administrator rights.

### Turn the pane on

1. Open Merlit, click the gear icon (**Settings**) and go to **Word pane**. Switch on **Word pane for this Windows account**.
   Or run `merlit word enable` in a terminal.
2. Windows asks whether to install a certificate named **Merlit Word pane (localhost)**. Click **Yes**. The window can be behind
   the others, and Merlit waits two minutes for your answer. The certificate is made on your computer, is trusted for your
   Windows account only and cannot sign others; Word needs it to open the pane. If you click No, nothing stays installed.
3. Close Word and start it again. On the **Home** tab, click **Add-ins** and pick **Merlit**, if needed under **Developer Add-ins**.
   The **Merlit** button then stands on the Home tab and opens the pane at the right. The pane loads a part from Microsoft, so
   you need the internet, at least the first time.

Word forgets the button when you close it: pick Merlit under **Add-ins** again after each start of Word. This is
[a fault of Office](https://github.com/OfficeDev/office-js/issues/6973) since its update of September 2026, not of your install.

A small program, the Word service, now starts each time you sign in to Windows. It serves the pane on this computer only, also while
the Merlit window is closed. `merlit word status` shows whether all parts are there, and so does `merlit doctor`.

The certificate lasts two years. In its last month Settings and `merlit doctor` say so: click **Renew**, or run `merlit word enable`.

### Cite

- **Insert a citation.** Put the cursor where the citation goes, in the text or in a footnote. Type an author, a title, a year or
  a key under **Find a work** and click the work. Click more works to cite them together. Fill in **Page**, or a text
  **Before** and **After**, or tick **Leave the author out** if you need to. Click **Insert at the cursor**.
  For a work that needs none of this, click **Insert** beside it.
- **Cite more works at the same place.** Insert them one after the other: with the cursor right behind or before a citation, the
  works go into it (`[1, 3, 4]`, not `[1][3][4]`), and a work that is there already is not added again. With a space between,
  they become a citation of their own.
- **Change a citation.** Put the cursor in it. The pane shows its works; change them and click **Save changes**. To remove a
  citation, delete it in the text as any other text.
- **Insert the bibliography.** Put the cursor in the paragraph before its place and click **Insert bibliography**. Do not type
  in it: Merlit replaces what you type there.
- **Update.** Merlit brings all numbers and the bibliography up to date after each insert and change. After you moved or deleted
  citations yourself, or changed the details of a work in Merlit, click **Update**. In a very long document you can untick
  **Update after each insert and change** and click **Update** when you are done.
- **Choose the style** of the document under **Style of this document**. Ten styles come with Merlit. For another one, get its CSL
  file (for example from the [Zotero style repository](https://www.zotero.org/styles)) and choose it under **Add a style (CSL file)**,
  then pick it in the list. Some of these files only refer to another style; Merlit then names the one to get.
- **Open in Merlit** in the citation, or **Open** beside a work you found, shows the work in the Merlit window, which starts if needed.

A work that has no paper in your library goes in the **References** tab of Merlit: add it there by DOI, by title, by hand or from a BibTeX or
RIS file, and the pane finds it. If you later add the paper itself, the next Update uses the paper's details and the References
tab offers to remove the old entry.

### Convert a document with EndNote citations

1. Open the document and the Merlit pane. At **EndNote citations**, click **Preview the conversion**. Nothing changes yet. The pane
   lists the works it found in your library, the works it would add to your references, and the citations it cannot convert.
2. Click **Convert in a new document**. Merlit adds the new works to your references and opens a converted copy in a new window. Your
   document stays as it is.
3. In the new window, open the Merlit pane, choose the style, click **Update** and save the copy under a new name.

Compare the copy with your document before you go on with it.

### Share the document

A document with Merlit citations is an ordinary Word document. A co-author without Merlit reads, prints and edits it, and sees the
citations and the bibliography as you left them; they only cannot update them. The document holds a copy of the details of each
cited work (authors, title, journal, year, DOI and the like) and the name of the style. It does not hold your PDFs, your notes
or the place of your library. A co-author with Merlit can update the citations, also of works that are not in their library;
the pane offers to add those.

### What the messages mean

| Message | What to do |
|---|---|
| Word says that it cannot load or start the add-in, or shows an add-in error or an empty pane (the words differ between versions) | The Word service does not answer, or its certificate is not trusted. Run `merlit word enable` (or click **Repair** in Settings), then open the pane again. `merlit doctor` names the part that fails. |
| Word could not load its add-in library from Microsoft | Check the internet connection and open the pane again. |
| This version of Word is too old for the Merlit pane | Update Word: **File > Account > Update Options**. |
| There is no Merlit button on the Home tab | Choose **Home > Add-ins > Merlit**; Word needs this after each start (see [Turn the pane on](#turn-the-pane-on)). If Merlit is not in that list, close all Word windows and start Word again, then run `merlit word enable` if it is still missing. |
| The certificate is not trusted: it was refused, or the question of Windows was not answered in time | Turn the pane on again and click **Yes**. If you want to leave it, run `merlit word disable`, which clears a question that was answered too late. |
| Port 7879 of the Word service is used by a program | Close the program that the message names and try again. |
| Text changed by hand | You typed over a citation. **Keep this text** leaves yours, and Merlit no longer renumbers it; **Replace it** writes Merlit's text. |
| Not in your library | The document cites a work that your library does not have, for example one of a co-author. It still works; **Add to the references** keeps the work in your library too. |
| Missing: ... You can still insert it | The work lacks a detail, such as the journal. Add it in Merlit and click **Update**. |
| This document uses the style ..., which is not in this library | Choose another style, or add its CSL file. Nothing changes until then. |
| Written by a newer version of Merlit | Someone used a newer Merlit. The citation stays as it is, but this version cannot update the document: [update Merlit](#update). |
| Data that Merlit cannot read | A citation is damaged. Delete it and insert it again; until then the document cannot be updated. |

### Limits

- Citations work in the text, footnotes and endnotes, not in headers, footers or text boxes.
- Names show as initials (J. Doe) when your library has only initials, also in styles that write full first names.
- With Track Changes on, what an update rewrites is not marked as a change, nor are works added to a citation. A new citation is marked.
- Two citations that already stand next to each other stay two: delete one and insert its works beside the other.
- **Ctrl+Z** right after an update takes it back in one step, but Word does not always put back the citations in footnotes. Click
  **Update** to set them right. After a failed update, Word's list of earlier steps is empty.
- A document with hundreds of citations takes several seconds to update, and longer when all numbers change.
- The conversion leaves EndNote citations in headers, footers, comments and text boxes as they are, and does not see citations
  that are still plain text, such as `{Doe, 2019 #7}`. Documents of other citation programs cannot be converted.

### Turn the pane off

Switch it off in **Settings > Word pane**, or run `merlit word disable`. Windows asks to delete the certificate: click **Yes**. This
removes the certificate, the button in Word and the start at sign-in. Your documents and your references stay.

### Check the Word pane

After an install or an update you can try all of it in a few minutes, in a new document:

1. **Enable**: `merlit word enable`, click **Yes**, start Word again, choose **Home > Add-ins > Merlit** and open the pane.
2. **Insert**: insert a citation of two works, then the bibliography.
3. **Footnote**: make a footnote and insert a citation in it.
4. **Update**: choose a numeric style (IEEE), move a citation to another place, click **Update**; the numbers follow.
5. **Style change**: choose APA; the citations and the bibliography change.
6. **EndNote conversion**: open a copy of a document with EndNote citations, preview, convert, and Update the new document.
7. **Open in Merlit**: click it on a paper, with the Merlit window closed and with it open.
8. **Sign out and in**: sign in to Windows again, do not start Merlit, and open the pane in Word.
9. **Disable**: `merlit word disable`, click **Yes**. `merlit word status` says `off`, and after a new start of Word Merlit is no longer under **Home > Add-ins**.

## Update

```bash
merlit self-update
```

It replaces `merlit` with the newest release; `merlit self-update --check` only says whether there is one.
This works for a copy put in place by the PowerShell or shell installer (they leave an install receipt).
With the MSI or a `cargo install` build there is no receipt: the command prints how to update and exits
0. Then rerun the installer, or install the new MSI, from the
[Releases page](https://github.com/rtonneau/Merlit/releases). After an update, `merlit data update`
rewrites the template files of your Data root.

If the [Word pane](#8-cite-in-word-windows) is on, `merlit self-update` stops its service and starts it again. Before you install a new
MSI or rerun the installer, run `merlit word stop`, and `merlit word start` afterwards.

## Uninstall

> [!IMPORTANT]
> If you turned the [Word pane](#8-cite-in-word-windows) on, run `merlit word disable` **first**, and click **Yes** when Windows asks.
> Without Merlit, its certificate, the button in Word and the start at sign-in would stay. If you uninstalled Merlit
> already, install it again, run the command, then uninstall.

If you used the MSI, uninstall **merlit** from **Settings > Apps**; its Start menu entry goes with it. Otherwise
delete `merlit` (`merlit.exe` on Windows) from `~/.cargo/bin`, and the icon: **Merlit** in your Start menu
(right-click, **Open file location**), or `~/Applications/Merlit.app` on macOS. Your Data root is never touched.

## Build from source

See the [README](../README.md#install): `./dashboard/install.ps1` on Windows, or the two commands it runs
on another system (Rust stable and Node.js needed).
