//! The Word service (ADR 0023): a light process that serves the Word pane on loopback. It reads the Data root
//! itself for every request, so the Dashboard can be closed, and a change of the files, or of the Data root in
//! the User config, shows at once. It builds no index.
//!
//! [`service`] has the listener and the routes; [`guard`] refuses every request that is not the pane's;
//! [`library`] finds the works and formats a document.

use std::path::PathBuf;

use merlit_cli::word::{self, Address};

mod guard;
mod library;
mod service;

/// The options of `merlit word serve`. The Data root is the command's global `--data`.
#[derive(clap::Args)]
pub struct Args {
    /// Another port than the one the manifest names (for tests)
    #[arg(long, hide = true, default_value_t = word::PORT)]
    port: u16,
    /// Serve plain HTTP, without a certificate (debug builds only, to check the pane)
    #[cfg(debug_assertions)]
    #[arg(long, hide = true)]
    http: bool,
}

impl Args {
    fn address(&self) -> Address {
        #[cfg(debug_assertions)]
        if self.http {
            return Address { scheme: word::Scheme::Http, port: self.port };
        }
        Address { port: self.port, ..Address::default() }
    }
}

/// Serve the Word pane until the process ends (`merlit word serve`); Ok at once when the Word service already
/// runs at this address. `data`: the `--data` given; without it MERLIT_DATA or the User config is read at each
/// request.
pub fn run(data: Option<PathBuf>, args: &Args) -> Result<(), String> {
    service::run(data, args.address())
}
