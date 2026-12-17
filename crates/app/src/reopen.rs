//! File > Open library folder: Merlit starts again on another library folder. The window runs the
//! steps (`window.rs`): the folder window, the check of the folder (`merlit_cli::setup::check`:
//! nothing is made or written), the question of the close (`close.rs`), then the making of the
//! folder and the User config, and the new process once this one has ended. This module has the
//! refusals, the dialogs and the new process.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use merlit_cli::setup;
use merlit_dashboard::canonicalize;
use tao::event_loop::EventLoopProxy;
use tao::window::Window;

use crate::window::Message;

/// Why the library folder cannot be changed from this window, None when it can. Only the folder
/// the User config names is the window's to change: not one given with `--data` (`data`), nor one
/// named by MERLIT_DATA (`env`, when set and not empty), nor one that `joined` Dashboard shows,
/// which another process owns. Nothing is written then.
pub fn fixed_library(data: Option<&Path>, env: Option<&OsStr>, joined: bool) -> Option<String> {
    let go_on = "The library folder was not changed.";
    if data.is_some() {
        return Some(format!(
            "The library folder is given by --data on the command line, so it cannot be changed from this window. Start Merlit without --data to choose another one. {go_on}"
        ));
    }
    if let Some(value) = env {
        return Some(format!(
            "The library folder is named by the MERLIT_DATA variable ({}), which wins over the setting, so it cannot be changed from this window. Unset MERLIT_DATA and start Merlit again to choose another one. {go_on}",
            value.to_string_lossy()
        ));
    }
    joined.then(|| {
        format!(
            "This window shows the Dashboard of another Merlit process (`merlit dashboard`), which owns the library. Close that Dashboard and start Merlit again to choose another folder. {go_on}"
        )
    })
}

/// Is `chosen` the library folder that is open (`root`, as the Dashboard names it)? Choosing it
/// changes nothing.
pub fn same_library(chosen: &Path, root: &Path) -> bool {
    canonicalize(chosen).unwrap_or_else(|_| chosen.to_path_buf()) == root
}

/// What a folder that the user chose leads to.
#[derive(Debug)]
pub enum Next {
    /// The folder may be used: ask the question of the close, then apply it.
    Use(setup::Chosen),
    /// It is the open library: nothing changes.
    Same,
    /// It holds other files: offer this subfolder of it.
    Offer(PathBuf),
    /// It cannot be used, for this reason (or its subfolder, for the same).
    Refused(String),
}

/// What the folder `path` leads to, changing nothing. `subfolder`: it is the subfolder `setup`
/// offered, which is refused when it holds other files too. `root`: the open library.
pub fn next(path: &Path, subfolder: bool, root: &Path) -> Next {
    match setup::check(path) {
        Ok(Some(chosen)) if same_library(chosen.path(), root) => Next::Same,
        Ok(Some(chosen)) => Next::Use(chosen),
        Ok(None) if subfolder => Next::Refused(setup::not_usable(path)),
        Ok(None) => Next::Offer(path.join(setup::SUBFOLDER)),
        Err(reason) => Next::Refused(reason),
    }
}

/// The new Merlit: this executable with the arguments of this one, so the port and the launchers
/// stay; not `--open`, which names a work of the library that was open. `--data` is never among them: a
/// window started with it cannot change the library.
fn command(exe: &Path, args: impl IntoIterator<Item = OsString>) -> Command {
    let mut command = Command::new(exe);
    command.args(args.into_iter().filter(|a| !a.to_string_lossy().starts_with(merlit_cli::open::OPTION)));
    command
}

/// Start Merlit again. Call it once the server has ended and the instance is dropped: the new
/// process needs the port and the instance.
pub fn start_again(exe: &Path) -> Result<(), String> {
    command(exe, std::env::args_os().skip(1)).spawn().map(drop).map_err(|e| {
        format!("The library folder is set, but Merlit could not start again: {e}. Start it from its icon.")
    })
}

/// The folder window, over `window`, starting in `current`; it ends with [`Message::Chosen`], or
/// with [`Message::Again`]`(false)` when the user cancels. Not a blocking dialog: the event loop
/// goes on.
pub fn pick_folder(window: &Window, runtime: &tokio::runtime::Handle, proxy: &EventLoopProxy<Message>, current: &Path) {
    let picked = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_title("Choose the Merlit library folder")
        .set_directory(current)
        .pick_folder();
    let proxy = proxy.clone();
    runtime.spawn(async move {
        let _ = proxy.send_event(match picked.await {
            Some(folder) => Message::Chosen(folder.path().to_path_buf(), false),
            None => Message::Again(false),
        });
    });
}

/// The question of the subfolder `sub` of a folder that holds other files; it ends with
/// [`Message::Chosen`] when the user accepts it, else with [`Message::Again`]`(true)`.
pub fn offer_subfolder(
    window: &Window,
    runtime: &tokio::runtime::Handle,
    proxy: &EventLoopProxy<Message>,
    chosen: &Path,
    sub: PathBuf,
) {
    use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
    let answer = AsyncMessageDialog::new()
        .set_parent(window)
        .set_title("Merlit")
        .set_level(MessageLevel::Warning)
        .set_description(merlit_cli::setup::subfolder_question(chosen, &sub))
        .set_buttons(MessageButtons::YesNo)
        .show();
    let proxy = proxy.clone();
    runtime.spawn(async move {
        let _ = proxy.send_event(if answer.await == MessageDialogResult::Yes {
            Message::Chosen(sub, true)
        } else {
            Message::Again(true)
        });
    });
}

/// Tell `text`; it ends with [`Message::Again`]`(again)`: true, the folder window comes back.
pub fn tell(
    window: &Window,
    runtime: &tokio::runtime::Handle,
    proxy: &EventLoopProxy<Message>,
    text: &str,
    again: bool,
) {
    use rfd::{AsyncMessageDialog, MessageLevel};
    let shown = AsyncMessageDialog::new()
        .set_parent(window)
        .set_title("Merlit")
        .set_level(MessageLevel::Error)
        .set_description(text)
        .show();
    let proxy = proxy.clone();
    runtime.spawn(async move {
        shown.await;
        let _ = proxy.send_event(Message::Again(again));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // scenario: desktop-app/Fixed library cannot be changed
    #[test]
    fn a_library_fixed_by_the_data_option_the_variable_or_a_joined_server_is_refused_with_its_reason() {
        let dir = std::env::temp_dir();
        let reason = |data: Option<&Path>, env: Option<&str>, joined| fixed_library(data, env.map(OsStr::new), joined);
        assert_eq!(reason(None, None, false), None);
        assert!(reason(Some(&dir), None, false).unwrap().contains("--data"));
        let by_variable = reason(None, Some("D:\\other"), false).unwrap();
        assert!(by_variable.contains("MERLIT_DATA") && by_variable.contains("D:\\other"), "{by_variable}");
        assert!(reason(None, None, true).unwrap().contains("another Merlit process"));
        // each says that nothing changed, and the first cause is the one told
        for text in [reason(Some(&dir), None, false), Some(by_variable), reason(None, None, true)] {
            assert!(text.unwrap().ends_with("The library folder was not changed."));
        }
        assert!(reason(Some(&dir), Some("x"), true).unwrap().contains("--data"));
    }

    #[test]
    fn the_folder_that_is_open_is_the_same_library_however_it_is_named() {
        let root = canonicalize(&std::env::temp_dir()).unwrap();
        assert!(same_library(&root.join("."), &root));
        assert!(same_library(&root, &root));
        assert!(!same_library(&root.join("not here"), &root));
        assert!(!same_library(root.parent().unwrap_or(&root).join("elsewhere").as_path(), &root));
    }

    // scenario: desktop-app/Merlit reopens on the chosen library
    #[test]
    fn the_new_process_is_this_executable_with_the_arguments_of_this_one() {
        let exe = Path::new("C:\\Merlit\\merlit.exe");
        let args = [
            "app",
            "--port",
            "9001",
            "--launcher",
            "my-runner x",
            "--ingest-launcher",
            "ingest-it",
            "--generator",
            "gen",
        ]
        .map(OsString::from);
        let new = command(exe, args.iter().cloned().chain(["--open=paper:2020_Doe".into()]));
        assert_eq!(new.get_program(), exe.as_os_str());
        assert_eq!(new.get_args().map(OsStr::to_os_string).collect::<Vec<_>>(), args);
    }
}
