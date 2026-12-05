//! `literarthur`: the command-line tool of the LiterArthur knowledge base.
//!
//! Install it once per machine with `cargo install --path crates/cli` (`dashboard/install.ps1`
//! does it) so that `literarthur` is on `PATH`. Every command takes the repository root from
//! `--root`, else the nearest ancestor of the working directory that holds `papers/` and
//! `tags.toml`.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use literarthur_cli::{find_root, hooks, issue, page, settings};

#[derive(Parser)]
#[command(name = "literarthur", version, about = "The LiterArthur knowledge-base tool")]
struct Cli {
    /// The repository root (default: found from the working directory)
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print this machine's settings file path and its values
    Settings {
        /// The machine whose settings to read (default: this computer, upper-cased)
        #[arg(long)]
        machine: Option<String>,
    },
    /// Issues for the user (issues/README.md)
    Issue {
        #[command(subcommand)]
        action: IssueCommand,
    },
    /// Locate one page of a paper's PDF in the PDF store; with --png, render it to the temp directory
    Page {
        /// The paper's key from its card (e.g. Chappuis_2024)
        key: String,
        /// The PDF page index, 1-based (as in the `<!-- page N -->` markers)
        page: u32,
        /// Also render the page to a PNG in the OS temp directory
        #[arg(long)]
        png: bool,
        /// The page is of the paper's supplement PDF
        #[arg(long)]
        si: bool,
    },
    /// Install the git pre-commit hook that runs the base check
    InstallHooks {
        /// Replace a pre-commit hook this command did not write
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum IssueCommand {
    /// File a new open issue; prints its path
    File(FileArgs),
}

#[derive(Args)]
struct FileArgs {
    /// The paper the issue concerns (folder name or key)
    #[arg(long, allow_hyphen_values = true)]
    paper: String,
    /// The task that raised it
    #[arg(long, allow_hyphen_values = true)]
    task: Option<String>,
    // A title or text may start with `-` (a negative number, a Markdown list), as issues.py allowed.
    #[arg(long, allow_hyphen_values = true)]
    title: String,
    /// The issue text
    #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
    body: Option<String>,
    /// Read the issue text from a file, or from standard input with `-`
    #[arg(long)]
    body_file: Option<PathBuf>,
    /// `error` (the default) or `warning`
    #[arg(long, default_value = "error")]
    severity: String,
    /// The date in the file name, YYYY-MM-DD (default: today; for tests)
    #[arg(long, hide = true)]
    today: Option<String>,
}

fn root_of(cli: &Cli) -> Result<PathBuf, String> {
    if let Some(r) = &cli.root {
        return Ok(r.clone());
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    find_root(&cwd).ok_or_else(|| {
        format!("{} is not inside a LiterArthur repository (no papers/ and tags.toml above it); use --root", cwd.display())
    })
}

fn body_of(a: &FileArgs) -> Result<String, String> {
    match (&a.body, &a.body_file) {
        (Some(b), _) => Ok(b.clone()),
        (None, Some(f)) if f.as_os_str() == "-" => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).map_err(|e| format!("cannot read standard input: {e}"))?;
            Ok(s)
        }
        (None, Some(f)) => std::fs::read_to_string(f).map_err(|e| format!("cannot read {}: {e}", f.display())),
        (None, None) => Err("give --body or --body-file".into()),
    }
}

fn run(cli: &Cli) -> Result<(), String> {
    let root = root_of(cli)?;
    match &cli.command {
        Command::Settings { machine } => {
            let machine = machine.as_ref().map(|m| m.trim().to_uppercase()).unwrap_or_else(settings::machine_name);
            print!("{}", settings::report(&root, &machine)?);
        }
        Command::Issue { action: IssueCommand::File(a) } => {
            let body = body_of(a)?;
            let new = issue::NewIssue {
                paper: &a.paper,
                task: a.task.as_deref(),
                title: &a.title,
                body: &body,
                severity: &a.severity,
                today: a.today.as_deref(),
            };
            println!("{}", issue::file(&root, &new)?.display());
        }
        Command::Page { key, page, png, si } => {
            print!("{}", page::run(&root, &settings::machine_name(), key, *page, *png, *si)?.report());
        }
        Command::InstallHooks { force } => println!("installed {}", hooks::install(&root, *force)?.display()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("literarthur: {e}");
            ExitCode::from(1)
        }
    }
}
