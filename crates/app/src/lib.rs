//! `merlit app`: the Dashboard in a native window of its own, on Windows and macOS. The window is
//! one more client of the Dashboard server ([`merlit_dashboard::start`]), which runs in this process
//! unless a `merlit dashboard` already serves the same Data root (`start`).
//! Other systems get [`no_window_message`].

use std::path::PathBuf;

use merlit_dashboard::{Args, StartError};

#[cfg(any(windows, target_os = "macos"))]
mod close;
mod geometry;
#[cfg(any(windows, target_os = "macos"))]
mod help;
#[cfg(any(windows, target_os = "macos"))]
mod instance;
mod links;
#[cfg(any(windows, target_os = "macos"))]
mod menu;
#[cfg(any(windows, target_os = "macos"))]
mod reopen;
#[cfg(any(windows, target_os = "macos"))]
mod start;
#[cfg(any(windows, target_os = "macos"))]
mod window;

/// What `merlit app` says on a system without a window: the browser version still works.
pub fn no_window_message() -> String {
    "merlit app opens a window on Windows and macOS only; run `merlit dashboard` and open http://127.0.0.1:7878 in a browser".into()
}

/// Show the Dashboard of the Data root (`data`: the `--data` given, else MERLIT_DATA, else the User
/// config) in a window, and return when the window closes. At once when the window is already open:
/// that one comes to the front. An error is also shown in a message box when nobody reads the
/// standard error the command prints it on, as after a start from the icon. `open`: what the window
/// is to show ([`merlit_cli::open::Target`]); one that is malformed or not in its library changes nothing.
pub fn run(data: Option<PathBuf>, args: &Args, open: Option<&str>) -> Result<(), StartError> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        // Windows without `consoleAllocationPolicy` (before 11 24H2) opens a console for an icon start: close it.
        #[cfg(windows)]
        merlit_cli::setup::leave_own_console();
        start::run(data, args, open).inspect_err(|e| {
            if merlit_cli::setup::errors_unread() {
                merlit_cli::setup::message(&e.message);
            }
        })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (data, args, open);
        Err(StartError { message: no_window_message(), code: 1 })
    }
}

#[cfg(test)]
mod tests {
    // scenario: desktop-app/System without a window is told
    #[test]
    fn the_message_for_a_system_without_a_window_names_the_browser_command() {
        assert!(super::no_window_message().contains("`merlit dashboard`"));
    }
}
