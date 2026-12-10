//! Start a desktop program detached from this process (it outlives it), with no output kept.
//! The Dashboard server and `literarthur figures open` share it.

use std::ffi::OsStr;
use std::path::Path;

/// Start `exe` with `args`. On Windows: its own process group and, when the job allows it,
/// breakaway from the job of `cargo run`.
pub fn gui<I, S>(exe: &Path, args: I) -> std::io::Result<()>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        if cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB).spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP).spawn().map(|_| ())
    }
    #[cfg(not(windows))]
    {
        cmd.spawn().map(|_| ())
    }
}
