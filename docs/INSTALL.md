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

## Uninstall

If you used the MSI, uninstall **merlit** from **Settings > Apps**; its Start menu entry goes with it. Otherwise
delete `merlit` (`merlit.exe` on Windows) from `~/.cargo/bin`, and the icon: **Merlit** in your Start menu
(right-click, **Open file location**), or `~/Applications/Merlit.app` on macOS. Your Data root is never touched.

## Build from source

See the [README](../README.md#install): `./dashboard/install.ps1` on Windows, or the two commands it runs
on another system (Rust stable and Node.js needed).
