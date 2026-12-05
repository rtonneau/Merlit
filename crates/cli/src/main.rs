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
use literarthur_cli::{dedup, find_root, flatten, hooks, issue, page, review, settings};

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
    /// The `[@...]` citations of a draft and the candidates for a claim (the /review-draft skill); prints JSON
    Review {
        #[command(subcommand)]
        action: ReviewCommand,
    },
    /// Flatten the base: `<TOPIC>/<folder>/` becomes `papers/<folder>/`, in the repository and the PDF store
    Flatten(FlattenArgs),
    /// Duplicate checks of the base (the ingest skill's scan, the OCR guard); answers JSON
    Dedup {
        #[command(subcommand)]
        action: DedupCommand,
    },
    /// Install the git pre-commit hook that runs the base check
    InstallHooks {
        /// Replace a pre-commit hook this command did not write
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum ReviewCommand {
    /// The citations of a draft: raw, key, record, suffix, line, sentence
    Extract {
        /// The Markdown draft (it may live anywhere)
        draft: PathBuf,
    },
    /// The citations of a draft with their sources in the base (folder, card, page text, record, errors)
    Resolve {
        /// The Markdown draft (it may live anywhere)
        draft: PathBuf,
    },
    /// Candidate records and cards for a claim, by case-insensitive substring match
    Search {
        /// The terms to look for (a term that starts with `-` follows `--`; a negative number needs none)
        #[arg(required = true, num_args = 1.., allow_negative_numbers = true)]
        terms: Vec<String>,
        /// The most hits kept in each list
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[derive(Args)]
struct FlattenArgs {
    /// List every move, change nothing
    #[arg(long)]
    dry_run: bool,
    /// The PDF store root (default: pdf_store of this machine's settings)
    #[arg(long)]
    store: Option<PathBuf>,
    /// Leave the repository alone
    #[arg(long)]
    skip_repo: bool,
    /// Leave the PDF store alone
    #[arg(long)]
    skip_store: bool,
    /// Where to write the move manifest (default: <root>/.scratch/flatten-manifest-<time>.json)
    #[arg(long)]
    manifest: Option<PathBuf>,
    /// The topic folders to flatten
    #[arg(long, num_args = 1.., value_name = "TOPIC", default_values_t = flatten::LEGACY_TOPICS.map(String::from))]
    topics: Vec<String>,
    /// Move the store folders of MANIFEST back
    #[arg(long, value_name = "MANIFEST")]
    reverse: Option<PathBuf>,
}

#[derive(Subcommand)]
enum DedupCommand {
    /// The cards of the base as JSON: key, folder, title, doi
    Records {
        /// The papers folder (default: <root>/papers)
        #[arg(long)]
        papers: Option<PathBuf>,
    },
    /// Records matching the text of a PDF's first pages; standard input: {"pages": [...], "records": [...]}
    MatchText,
    /// Records matching a paper's DOI and titles; standard input: {"doi": ..., "titles": [...], "records": [...]}
    MatchIdentity,
    /// The PDFs that have a byte-identical file in the PDF store: {pdf: paper folder}
    StoredCopies {
        /// The PDF store root
        #[arg(long)]
        store: PathBuf,
        /// The PDFs to look for
        #[arg(required = true)]
        pdfs: Vec<PathBuf>,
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

/// A failed command: the message and the exit code (1; 2 for a usage error such as a missing draft).
struct Failure {
    message: String,
    code: u8,
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure { message, code: 1 }
    }
}

/// A draft file, read as `Path.read_text()` did.
fn draft_text(draft: &std::path::Path) -> Result<String, Failure> {
    if !draft.is_file() {
        return Err(Failure { message: format!("no draft file {}", draft.display()), code: 2 });
    }
    let bytes = std::fs::read(draft).map_err(|e| format!("cannot read {}: {e}", draft.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn stdin_text() -> Result<String, Failure> {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).map_err(|e| format!("cannot read standard input: {e}"))?;
    Ok(s)
}

/// `flatten` runs on a base that has no `papers/` yet: the root is `--root`, else the nearest
/// ancestor with a `tags.toml`.
fn flatten_root(cli: &Cli) -> Result<PathBuf, Failure> {
    if let Some(r) = &cli.root {
        return Ok(r.clone());
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    cwd.ancestors()
        .find(|d| d.join("tags.toml").is_file())
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| format!("{} is not inside a LiterArthur repository (no tags.toml above it); use --root", cwd.display()).into())
}

fn run_flatten(cli: &Cli, a: &FlattenArgs) -> Result<(), Failure> {
    let o = flatten::Options {
        root: flatten_root(cli)?,
        store: a.store.clone(),
        topics: a.topics.clone(),
        skip_repo: a.skip_repo,
        skip_store: a.skip_store,
        dry_run: a.dry_run,
        manifest: a.manifest.clone(),
        reverse: a.reverse.clone(),
    };
    flatten::run(&o, &settings::machine_name(), &flatten::Mover::real(), &mut |line| println!("{line}")).map_err(|e| match e {
        flatten::Error::Usage(message) => Failure { message, code: 2 },
        flatten::Error::Failed(message) => Failure { message, code: 1 },
    })
}

fn run(cli: &Cli) -> Result<(), Failure> {
    // `flatten` and the stdin-driven `dedup` checks need no `papers/` folder.
    match &cli.command {
        Command::Flatten(a) => return run_flatten(cli, a),
        Command::Dedup { action: DedupCommand::Records { papers: Some(papers) } } => {
            println!("{}", dedup::records(papers));
            return Ok(());
        }
        Command::Dedup { action: DedupCommand::MatchText } => {
            println!("{}", dedup::match_text(&stdin_text()?)?);
            return Ok(());
        }
        Command::Dedup { action: DedupCommand::MatchIdentity } => {
            println!("{}", dedup::match_identity(&stdin_text()?)?);
            return Ok(());
        }
        Command::Dedup { action: DedupCommand::StoredCopies { store, pdfs } } => {
            println!("{}", dedup::stored_copies(pdfs, store)?);
            return Ok(());
        }
        _ => {}
    }
    // `review extract` reads only the draft; no repository needed.
    if let Command::Review { action: ReviewCommand::Extract { draft } } = &cli.command {
        println!("{}", review::extract(&draft_text(draft)?).dump());
        return Ok(());
    }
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
        Command::Review { action } => {
            let json = match action {
                ReviewCommand::Extract { .. } => unreachable!("handled above"),
                ReviewCommand::Resolve { draft } => review::resolve(&draft_text(draft)?, &root),
                ReviewCommand::Search { terms, limit } => review::search(terms, &root, *limit),
            };
            println!("{}", json.dump());
        }
        Command::Dedup { action: DedupCommand::Records { papers } } => {
            let papers = papers.clone().unwrap_or_else(|| root.join("papers"));
            println!("{}", dedup::records(&papers));
        }
        Command::Flatten(_) | Command::Dedup { .. } => unreachable!("handled above"),
        Command::InstallHooks { force } => println!("installed {}", hooks::install(&root, *force)?.display()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("literarthur: {}", e.message);
            ExitCode::from(e.code)
        }
    }
}
