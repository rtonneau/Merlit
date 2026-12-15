//! `merlit app`: the Dashboard in a native window of its own, on Windows and macOS. The window is
//! one more client of the Dashboard server ([`merlit_dashboard::start`]), which runs in this process.
//! Other systems get [`no_window_message`].

use std::path::PathBuf;

use merlit_dashboard::{Args, StartError};

mod geometry;
mod links;
#[cfg(any(windows, target_os = "macos"))]
mod window;

/// What `merlit app` says on a system without a window: the browser version still works.
pub fn no_window_message() -> String {
    "merlit app opens a window on Windows and macOS only; run `merlit dashboard` and open http://127.0.0.1:7878 in a browser".into()
}

/// Show the Dashboard of the Data root (`data`: the `--data` given, else MERLIT_DATA, else the User
/// config) in a window, and return when the window closes.
pub fn run(data: Option<PathBuf>, args: &Args) -> Result<(), StartError> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        window::run(data, args)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (data, args);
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
