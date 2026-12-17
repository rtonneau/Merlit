//! `merlit self-update`: replace an installer-installed `merlit` with the newest GitHub Release.
//!
//! The cargo-dist shell and PowerShell installers write an install receipt
//! (`<config dir>/merlit/merlit-receipt.json`); axoupdater reads it, asks GitHub Releases for the
//! newest version and reruns the release's installer. Without a receipt (the MSI, `cargo install`, a
//! build from source) there is nothing to update in place, so the command says how to update and
//! exits 0. The receipt folder is `AXOUPDATER_CONFIG_PATH` when set (the tests use it), else the
//! user's config dir. The Word service runs the program that is replaced: it is stopped for the time of the update.

use std::io::Write;

use axoupdater::{AxoUpdater, AxoupdateError};
use merlit_cli::word::setup::during_update;

const RELEASES_URL: &str = "https://github.com/rtonneau/Merlit/releases";

/// The text printed when this binary was not put in place by a cargo-dist script installer.
fn no_receipt_hint() -> String {
    format!(
        "merlit was not installed by the script installer, so it cannot update itself.\n\
         To update, rerun the installer you used (the one-line PowerShell or shell command, or the MSI)\n\
         from the Releases page: {RELEASES_URL}\n\
         If you built it with `cargo install`, run `cargo install --path crates/merlit --force` instead.\n"
    )
}

/// Run `merlit self-update` (or `--check`). Returns the exit code: 0 on success or when there is no
/// receipt, 1 when the check or the update fails.
pub fn run(check_only: bool, out: &mut dyn Write) -> u8 {
    match run_inner(check_only, out) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("merlit self-update: {e}");
            1
        }
    }
}

fn run_inner(check_only: bool, out: &mut dyn Write) -> Result<(), String> {
    let mut updater = AxoUpdater::new_for("merlit");
    if updater.load_receipt().is_err() || !matches!(updater.check_receipt_is_for_this_executable(), Ok(true)) {
        // no receipt, or one that belongs to another copy of merlit than this executable
        write!(out, "{}", no_receipt_hint()).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let current = env!("CARGO_PKG_VERSION").parse().map_err(|e| format!("bad version: {e}"))?;
    updater.set_current_version(current).map_err(describe)?;
    if check_only {
        let needed = updater.is_update_needed_sync().map_err(describe)?;
        let msg = if needed {
            format!(
                "A newer merlit is available (this is {}). Run `merlit self-update` to install it.",
                env!("CARGO_PKG_VERSION")
            )
        } else {
            format!("merlit {} is the newest release.", env!("CARGO_PKG_VERSION"))
        };
        writeln!(out, "{msg}").map_err(|e| e.to_string())?;
        return Ok(());
    }
    let done = match updater.is_update_needed_sync().map_err(describe)? {
        true => {
            let (done, not_started) = during_update(|| updater.run_sync().map_err(describe))?;
            if let Some(why) = not_started {
                eprintln!("merlit self-update: {why}");
            }
            done?
        }
        false => None,
    };
    match done {
        Some(done) => writeln!(
            out,
            "Updated merlit to {}. Run `merlit data update` to refresh the Data root templates.",
            done.new_version
        ),
        None => writeln!(out, "merlit {} is the newest release.", env!("CARGO_PKG_VERSION")),
    }
    .map_err(|e| e.to_string())
}

fn describe(e: AxoupdateError) -> String {
    e.to_string()
}
