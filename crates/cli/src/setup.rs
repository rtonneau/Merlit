//! `merlit setup`: choose the library folder (the Data root) of the current user, without risk to the
//! files already in the folder (spec `library-setup`).
//!
//! The decisions are in [`run`]; what is asked of the user goes through the [`Ask`] trait, so tests
//! need no window. [`system_ask`] makes the real one: the system folder window (Windows and macOS,
//! when a desktop is there), else typed questions on standard input, where the end of input is a
//! cancel.
//!
//! A folder that is missing or empty becomes a Data root (`data::init`); a Data root is set as it is;
//! a folder with other files is never touched: setup offers its `Merlit-data` subfolder instead. A
//! folder given on the command line is never asked about: it is used, or the setup fails.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use crate::app_icon;
use crate::data::{self, FORMAT, MARKER};
use crate::dataroot;

/// The subfolder offered in a folder that holds other files.
pub const SUBFOLDER: &str = "Merlit-data";

/// What setup asks of the user.
pub trait Ask {
    /// The library folder, starting from `current`; None when the user cancels, Err when the answer cannot be read.
    fn folder(&mut self, current: Option<&Path>, out: &mut dyn Write) -> Result<Option<PathBuf>, String>;
    /// Is the subfolder `sub` of `chosen` (which holds other files) accepted?
    fn subfolder(&mut self, chosen: &Path, sub: &Path, out: &mut dyn Write) -> bool;
    /// Something the user must know. The window shows it itself: there may be no console to read `out`.
    fn tell(&mut self, text: &str, out: &mut dyn Write) {
        let _ = writeln!(out, "{text}");
    }
    /// The error setup ends with, which the command prints; the window shows it too.
    fn failed(&mut self, _error: &str) {}
    /// The refusal of a folder given with `--data`, which the command prints; shown only when nobody could read that.
    fn given_refused(&mut self, _error: &str) {}
}

/// What a folder is, for setup.
enum Folder {
    /// Missing or empty: becomes a Data root.
    Make,
    /// Already a Data root of a format this build reads.
    Existing,
    /// Holds other files.
    Other,
}

fn inspect(path: &Path) -> Result<Folder, String> {
    if !path.exists() {
        return new_library(path);
    }
    if !path.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    if path.join(MARKER).is_file() {
        let format = data::marker_format(path)?;
        if format > FORMAT {
            return Err(format!(
                "{} has format {format}, this build reads format {FORMAT}: install the newer `merlit` to use it",
                path.join(MARKER).display()
            ));
        }
        return Ok(Folder::Existing);
    }
    let mut entries = std::fs::read_dir(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if entries.next().is_none() {
        return new_library(path);
    }
    Ok(Folder::Other)
}

/// `path` (missing or empty) may become a Data root unless it is inside one.
fn new_library(path: &Path) -> Result<Folder, String> {
    if let Some(outer) = path.ancestors().skip(1).find(|a| a.join(MARKER).is_file()) {
        return Err(format!(
            "{} is inside the library {}: choose a folder outside it",
            path.display(),
            outer.display()
        ));
    }
    Ok(Folder::Make)
}

/// Make `path` (missing or empty) a Data root. A failure part-way leaves no marker, so that the
/// incomplete folder is not taken for a library the next time.
fn make(path: &Path, out: &mut dyn Write) -> Result<(), String> {
    data::init(path, out).map_err(|e| unmark_incomplete(path, e))
}

/// Take the marker off a Data root that `data::init` could not finish; the error to show.
fn unmark_incomplete(path: &Path, error: String) -> String {
    // records.sqlite is the last file made: with it the library is whole and only the setting failed
    // shortcut: a disk that fills while that one file is written leaves it cut, `merlit build db` remakes it;
    // upgrade when `data::init` can say which step failed
    if !path.join("records.sqlite").is_file() && std::fs::remove_file(path.join(MARKER)).is_ok() {
        return format!(
            "{error}\nThe library in {} is incomplete and is not used: delete what is in it, or choose another folder",
            path.display()
        );
    }
    error
}

/// A folder that setup may use as it is or make a Data root: checked, nothing made or written yet.
#[derive(Debug)]
pub struct Chosen {
    path: PathBuf,
    /// Missing or empty: [`Chosen::apply`] makes it a Data root.
    make: bool,
}

impl Chosen {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Make the folder a Data root if it is not one, and set it as the library folder.
    pub fn apply(self, out: &mut dyn Write) -> Result<(), String> {
        if self.make {
            return make(&self.path, out);
        }
        let written = dataroot::set_data_root(&self.path)?;
        let _ = writeln!(out, "data_root = {} (in {})", written.display(), dataroot::config_path()?.display());
        Ok(())
    }
}

/// What setup may do with `path`, changing nothing: Err with the reason when it cannot be used at
/// all, None when it holds other files.
pub fn check(path: &Path) -> Result<Option<Chosen>, String> {
    Ok(match inspect(path)? {
        Folder::Make => Some(Chosen { path: path.to_path_buf(), make: true }),
        Folder::Existing => Some(Chosen { path: path.to_path_buf(), make: false }),
        Folder::Other => None,
    })
}

/// Set `path` as the library folder when setup may use it as it is or make it a Data root. Returns
/// false, having changed nothing, when it holds other files.
fn adopt(path: &Path, out: &mut dyn Write) -> Result<bool, String> {
    let Some(chosen) = check(path)? else { return Ok(false) };
    chosen.apply(out)?;
    Ok(true)
}

pub fn not_usable(path: &Path) -> String {
    format!(
        "{} holds other files and is not a Data root: give a missing or empty folder, or a Data root (setup never changes the files of another folder)",
        path.display()
    )
}

/// The question of the folder window: use the subfolder `sub` of `chosen`, which holds other files?
pub fn subfolder_question(chosen: &Path, sub: &Path) -> String {
    format!(
        "{} holds other files and is not a Merlit library. Its files are left unchanged.\n\nUse the subfolder {} instead?",
        chosen.display(),
        sub.display()
    )
}

/// `merlit setup`: choose the library folder ([`choose`]), then make the app icon of this copy. The icon
/// is also made when the user cancels, and its failure is a warning only: the exit status and the
/// folder are those of the choice.
pub fn run(given: Option<&Path>, ask: &mut dyn Ask, out: &mut dyn Write) -> Result<(), String> {
    choose(given, ask, out)?;
    match app_icon::create() {
        Ok(Some(icon)) => {
            let _ = writeln!(out, "Merlit icon: {}", icon.display());
        }
        Ok(None) => {}
        Err(e) => {
            let text = format!("warning: no Merlit icon was made ({e}); the rest of the setup is not affected");
            // `--data` never asks: a window there would hold a silent install
            if given.is_some() {
                let _ = writeln!(out, "{text}");
            } else {
                ask.tell(&text, out);
            }
        }
    }
    Ok(())
}

/// With `given` (`--data`) set that folder, else ask until a folder is set or the
/// user cancels (which is not an error).
fn choose(given: Option<&Path>, ask: &mut dyn Ask, out: &mut dyn Write) -> Result<(), String> {
    let warning = std::env::var_os(dataroot::DATA_ENV).filter(|v| !v.is_empty()).map(|v| {
        format!(
            "warning: {} is set ({}) and overrides the folder saved here: unset it for the saved folder to be used",
            dataroot::DATA_ENV,
            v.to_string_lossy()
        )
    });
    if let Some(path) = given {
        if let Some(w) = &warning {
            let _ = writeln!(out, "{w}");
        }
        // an unreadable User config fails before a folder is made
        return dataroot::config_data_root()
            .and_then(|_| adopt(path, out))
            .and_then(|used| if used { Ok(()) } else { Err(not_usable(path)) })
            .inspect_err(|e| ask.given_refused(e));
    }
    if let Some(w) = &warning {
        ask.tell(w, out);
    }
    interactive(ask, out).inspect_err(|e| ask.failed(e))
}

fn interactive(ask: &mut dyn Ask, out: &mut dyn Write) -> Result<(), String> {
    let current = dataroot::config_data_root()?;
    if let Some(c) = current.as_ref().filter(|c| !c.join(MARKER).is_file()) {
        ask.tell(
            &format!("The library folder set now, {}, holds no library. It may be renamed, not synced yet or on a drive that is not connected.", c.display()),
            out,
        );
    }
    loop {
        let Some(chosen) = ask.folder(current.as_deref(), out)? else {
            let text = match &current {
                Some(c) => format!("Cancelled: the library folder stays {}.", c.display()),
                None => "Cancelled: no library folder is set. Run `merlit setup` to set it later (or `merlit settings set-data <path>`).".into(),
            };
            ask.tell(&text, out);
            return Ok(());
        };
        let refused = match adopt(&chosen, out) {
            Ok(true) => return Ok(()),
            Ok(false) => {
                let sub = chosen.join(SUBFOLDER);
                if !ask.subfolder(&chosen, &sub, out) {
                    let _ = writeln!(out, "Nothing changed.");
                    continue;
                }
                // the subfolder follows the rules of any chosen folder; one that holds other files is refused, not offered again
                match adopt(&sub, out) {
                    Ok(true) => return Ok(()),
                    Ok(false) => not_usable(&sub),
                    Err(e) => e,
                }
            }
            Err(e) => e,
        };
        ask.tell(&refused, out);
    }
}

/// The questions typed on a reader (standard input); the end of input is a cancel.
struct Typed<R: BufRead>(R);

impl<R: BufRead> Typed<R> {
    /// The next line, trimmed; None at the end of input.
    fn line(&mut self) -> Result<Option<String>, String> {
        let mut s = String::new();
        match self.0.read_line(&mut s) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(s.trim().to_string())),
            Err(e) => Err(format!("cannot read the answer: {e}")),
        }
    }
}

impl<R: BufRead> Ask for Typed<R> {
    fn folder(&mut self, current: Option<&Path>, out: &mut dyn Write) -> Result<Option<PathBuf>, String> {
        // Enter keeps a library that is there; it never makes a new one in place of one not found
        let kept = current.filter(|c| c.join(MARKER).is_file());
        loop {
            let _ = match (current, kept) {
                (Some(c), Some(_)) => {
                    write!(out, "Library folder [{}] (Enter keeps it; end of input cancels): ", c.display())
                }
                (Some(c), None) => {
                    write!(out, "Library folder [{}] (type a path; end of input cancels): ", c.display())
                }
                _ => write!(out, "Library folder (end of input cancels): "),
            };
            let _ = out.flush();
            let line = self.line()?;
            let _ = writeln!(out);
            let Some(line) = line else { return Ok(None) };
            // a path copied from Explorer may carry quotes
            let line = line.trim_matches('"');
            if line.is_empty() {
                if let Some(c) = kept {
                    return Ok(Some(c.to_path_buf()));
                }
                continue;
            }
            let path = crate::ocr::expanduser(line);
            if path.is_absolute() {
                return Ok(Some(path));
            }
            let _ = writeln!(out, "{line} is not a full path: type it from the drive or the root folder.");
        }
    }

    fn subfolder(&mut self, chosen: &Path, sub: &Path, out: &mut dyn Write) -> bool {
        let _ = write!(
            out,
            "{} holds other files and is not a Merlit library; its files are left unchanged. Use the subfolder {} instead? [y/N] ",
            chosen.display(),
            sub.display()
        );
        let _ = out.flush();
        let answer = self.line();
        let _ = writeln!(out);
        matches!(answer, Ok(Some(a)) if ["y", "yes"].contains(&a.to_lowercase().as_str()))
    }
}

/// The system folder window and message box.
struct Window {
    /// What the command prints was on a console of its own, now closed (the MSI's wizard starts it so).
    unread: bool,
}

impl Ask for Window {
    fn folder(&mut self, current: Option<&Path>, _out: &mut dyn Write) -> Result<Option<PathBuf>, String> {
        Ok(window::folder(current))
    }

    fn subfolder(&mut self, chosen: &Path, sub: &Path, _out: &mut dyn Write) -> bool {
        window::yes_no(&subfolder_question(chosen, sub))
    }

    fn tell(&mut self, text: &str, out: &mut dyn Write) {
        let _ = writeln!(out, "{text}");
        window::message(text);
    }

    fn failed(&mut self, error: &str) {
        window::message(error);
    }

    fn given_refused(&mut self, error: &str) {
        if self.unread {
            window::message(&format!("The library folder was not set.\n\n{error}"));
        }
    }
}

/// The real [`Ask`]: the window when a desktop is there (and `typed` is false), else typed on standard input.
pub fn system_ask(typed: bool) -> Box<dyn Ask> {
    if !typed && window::available() {
        #[cfg(windows)]
        let unread = window::leave_own_console();
        #[cfg(not(windows))]
        let unread = false;
        Box::new(Window { unread })
    } else {
        Box::new(Typed(std::io::BufReader::new(std::io::stdin())))
    }
}

/// For `merlit app` on a Windows that ignores the manifest's `consoleAllocationPolicy` (before 11 24H2).
#[cfg(windows)]
pub use window::leave_own_console;

/// For `merlit app`, whose icon start has no terminal: its errors go to the message box then.
#[cfg(any(windows, target_os = "macos"))]
pub use window::{errors_unread, message};

#[cfg(any(windows, target_os = "macos"))]
mod window {
    use std::path::{Path, PathBuf};

    /// Can a window open? rfd returns nothing both for a cancel and for a failure, so look first.
    #[cfg(windows)]
    pub fn available() -> bool {
        use windows_sys::Win32::System::StationsAndDesktops::{
            GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
        };
        // WSF_VISIBLE, which windows-sys keeps in a feature this crate does not use
        const WSF_VISIBLE: u32 = 1;
        // SAFETY: the station handle is the process's own (not to be closed); `flags` is the size told.
        unsafe {
            let station = GetProcessWindowStation();
            let mut flags = USEROBJECTFLAGS { fInherit: 0, fReserved: 0, dwFlags: 0 };
            let mut needed = 0u32;
            // only the interactive window station (WinSta0) is visible: not a service, not an SSH session
            !station.is_null()
                && GetUserObjectInformationW(
                    station,
                    UOI_FLAGS,
                    (&mut flags as *mut USEROBJECTFLAGS).cast(),
                    std::mem::size_of::<USEROBJECTFLAGS>() as u32,
                    &mut needed,
                ) != 0
                && flags.dwFlags & WSF_VISIBLE != 0
        }
    }

    /// Close the console that Windows opened for this process alone, as when the MSI's wizard starts
    /// `merlit setup`: an empty console would stay behind the window. A terminal has its shell on the
    /// console too, and keeps it. True when the errors went to the console closed: not for a silent MSI,
    /// which reads them through a pipe and must never wait on a message box.
    #[cfg(windows)]
    pub fn leave_own_console() -> bool {
        use windows_sys::Win32::System::Console::{
            FreeConsole, GetConsoleMode, GetConsoleProcessList, GetStdHandle, SetStdHandle, STD_ERROR_HANDLE,
            STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };
        let mut processes = [0u32; 2];
        // SAFETY: the list is as long as told; the handles are this process's own.
        unsafe {
            if GetConsoleProcessList(processes.as_mut_ptr(), 2) != 1 {
                return false;
            }
            let mut unread = false;
            // a handle of the closed console may be given to a file opened later: forget it (a pipe or a file stays)
            for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                let mut mode = 0;
                if GetConsoleMode(GetStdHandle(id), &mut mode) != 0 {
                    SetStdHandle(id, std::ptr::null_mut());
                    unread |= id == STD_ERROR_HANDLE;
                }
            }
            FreeConsole();
            unread
        }
    }

    /// Does nobody read standard error? An icon start has none (nor has a console just closed by
    /// [`leave_own_console`]), and a start from the Word pane has the null device ([`crate::spawn::gui`]);
    /// a terminal, a pipe and a file are read.
    #[cfg(windows)]
    pub fn errors_unread() -> bool {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_CHAR};
        use windows_sys::Win32::System::Console::{GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE};
        let mut mode = 0;
        // SAFETY: only reads this process's own handle.
        unsafe {
            let handle = GetStdHandle(STD_ERROR_HANDLE);
            // a character device that is no console: the null device
            handle.is_null()
                || handle == INVALID_HANDLE_VALUE
                || (GetFileType(handle) == FILE_TYPE_CHAR && GetConsoleMode(handle, &mut mode) == 0)
        }
    }

    /// Does nobody read standard error? The Finder gives an app `/dev/null`.
    #[cfg(target_os = "macos")]
    pub fn errors_unread() -> bool {
        use std::os::{fd::AsFd, unix::fs::MetadataExt};
        let stderr = std::io::stderr().as_fd().try_clone_to_owned().and_then(|fd| std::fs::File::from(fd).metadata());
        matches!((stderr, std::fs::metadata("/dev/null")), (Ok(a), Ok(b)) if a.rdev() == b.rdev())
    }

    /// shortcut: a macOS session is taken for a desktop unless it is an ssh one; upgrade when a
    /// console-less launchd or a screen-less session shows up.
    #[cfg(target_os = "macos")]
    pub fn available() -> bool {
        std::env::var_os("SSH_CONNECTION").is_none() && std::env::var_os("SSH_TTY").is_none()
    }

    pub fn folder(current: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new().set_title("Choose the Merlit library folder");
        if let Some(dir) = current.filter(|c| c.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog.pick_folder()
    }

    pub fn message(text: &str) {
        rfd::MessageDialog::new().set_title("Merlit").set_description(text).show();
    }

    pub fn yes_no(text: &str) -> bool {
        rfd::MessageDialog::new()
            .set_title("Merlit")
            .set_description(text)
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    }
}

/// No system dialog on other systems: setup asks by typing.
#[cfg(not(any(windows, target_os = "macos")))]
mod window {
    use std::path::{Path, PathBuf};

    pub fn available() -> bool {
        false
    }

    pub fn folder(_current: Option<&Path>) -> Option<PathBuf> {
        None
    }

    pub fn message(_text: &str) {}

    pub fn yes_no(_text: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers from a list, and keeps what it was told: the window, without a window.
    struct Fake {
        folders: Vec<PathBuf>,
        told: Vec<String>,
    }

    impl Ask for Fake {
        fn folder(&mut self, _: Option<&Path>, _: &mut dyn Write) -> Result<Option<PathBuf>, String> {
            Ok(if self.folders.is_empty() { None } else { Some(self.folders.remove(0)) })
        }
        fn subfolder(&mut self, _: &Path, _: &Path, _: &mut dyn Write) -> bool {
            true
        }
        fn tell(&mut self, text: &str, _: &mut dyn Write) {
            self.told.push(text.into());
        }
        fn given_refused(&mut self, error: &str) {
            self.told.push(error.into());
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-setup-unit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // No folder here is ever set, so the User config (the scratch one of `.cargo/config.toml`) is not written.
    #[test]
    fn refusals_and_the_cancel_are_told_to_the_user() {
        let dir = tmp("told");
        let (newer, busy) = (dir.join("newer"), dir.join("busy"));
        std::fs::create_dir_all(&newer).unwrap();
        std::fs::write(newer.join(MARKER), "format = 99\n").unwrap();
        std::fs::create_dir_all(busy.join(SUBFOLDER)).unwrap();
        std::fs::write(busy.join(SUBFOLDER).join("mine.txt"), "mine").unwrap();
        let mut ask = Fake { folders: vec![newer, busy], told: vec![] };
        interactive(&mut ask, &mut std::io::sink()).unwrap();
        let told = ask.told.join("\n");
        assert!(
            told.contains("format 99") && told.contains("holds other files") && told.contains("Cancelled"),
            "{told}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // scenario: desktop-app/Cancel keeps the library
    // No folder is made or set here: `check` only looks (and `apply` would write the User config).
    #[test]
    fn the_check_of_a_folder_makes_and_writes_nothing_and_follows_the_rules_of_setup() {
        let dir = tmp("check");
        let (missing, empty, busy, library) =
            (dir.join("missing"), dir.join("empty"), dir.join("busy"), dir.join("library"));
        for d in [&empty, &busy, &library] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(busy.join("mine.txt"), "mine").unwrap();
        std::fs::write(library.join(MARKER), "format = 1\n").unwrap();
        assert_eq!(check(&missing).unwrap().unwrap().path(), missing);
        assert!(!missing.exists(), "checked, not made");
        assert!(check(&empty).unwrap().is_some() && std::fs::read_dir(&empty).unwrap().next().is_none());
        assert!(check(&library).unwrap().is_some());
        assert!(check(&busy).unwrap().is_none(), "other files: not usable as it is");
        assert!(std::fs::read_dir(&busy).unwrap().count() == 1);
        // inside a library: refused with the reason, before anything is made
        let inside = check(&library.join("sub")).unwrap_err();
        assert!(inside.contains("is inside the library"), "{inside}");
        assert!(!library.join("sub").exists());
        // not a folder
        assert!(check(&busy.join("mine.txt")).unwrap_err().contains("not a folder"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_given_folder_that_is_refused_is_told_and_fails() {
        let dir = tmp("given");
        std::fs::write(dir.join("mine.txt"), "mine").unwrap();
        let mut ask = Fake { folders: vec![], told: vec![] };
        let err = run(Some(&dir), &mut ask, &mut std::io::sink()).unwrap_err();
        assert_eq!(ask.told, [err]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_library_that_could_not_be_finished_is_not_taken_for_one() {
        let dir = tmp("half");
        std::fs::write(dir.join(MARKER), "format = 1\n").unwrap();
        assert!(unmark_incomplete(&dir, "disk full".into()).contains("incomplete"));
        assert!(matches!(inspect(&dir), Ok(Folder::Make)), "the marker is gone");
        // a whole library whose setting could not be written stays one
        std::fs::write(dir.join(MARKER), "format = 1\n").unwrap();
        std::fs::write(dir.join("records.sqlite"), "").unwrap();
        assert_eq!(unmark_incomplete(&dir, "config locked".into()), "config locked");
        assert!(matches!(inspect(&dir), Ok(Folder::Existing)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_answer_that_is_not_text_is_an_error_not_a_cancel() {
        let mut ask = Typed(std::io::Cursor::new(b"C:\\Universit\xe9\n".to_vec()));
        assert!(ask.folder(None, &mut std::io::sink()).is_err());
    }
}
