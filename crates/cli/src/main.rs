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
use literarthur_cli::apikeys::{self, Keys};
use literarthur_cli::{authors, build, check, crossref, dedup, digitise, find_root, flatten, hooks, issue, net, openalex, page, records, review, settings};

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
    /// API keys of outside services in the OS keyring (ADR 0005); never prints a value
    Apikeys {
        #[command(subcommand)]
        action: ApikeysCommand,
    },
    /// Crossref REST API access of the base: pools, pacing, the 30-day cache (exit 3: DOI not on Crossref)
    Crossref {
        #[command(subcommand)]
        action: CrossrefCommand,
    },
    /// OpenAlex connection test: is the API key set and accepted?
    Openalex {
        #[command(subcommand)]
        action: OpenalexCommand,
    },
    /// Import WebPlotDigitizer curve points (JSON project or CSV export) into a paper's records.yaml as digitised records
    Digitise(DigitiseArgs),
    /// Check the base: layout, cards, tags, page markers, corrections, records, digitised records, synthesis citations, generated files, authors.toml (exit 1 on an error)
    Check {
        /// Report only the errors of this paper folder (or card key)
        #[arg(long, value_name = "FOLDER|KEY", num_args = 0..=1, default_missing_value = check::NO_VALUE)]
        paper: Option<String>,
        /// Report only the errors of the paper folders absent from git revision REV (default HEAD)
        #[arg(long, value_name = "REV", num_args = 0..=1, require_equals = true, default_missing_value = "HEAD")]
        new: Option<String>,
        /// Print the result as one JSON object: {"papers": N, "errors": [{"message", "paper", "kind"}], "warnings": [...]}
        #[arg(long)]
        json: bool,
    },
    /// A paper's records.yaml: check it against the schema, or parse it for a script
    Records {
        #[command(subcommand)]
        action: RecordsCommand,
    },
    /// Files generated from the papers: INDEX.md, library.bib, the records database, records.yaml schema upgrades
    Build {
        #[command(subcommand)]
        action: BuildCommand,
    },
    /// Author details (authors.toml): proposals from OpenAlex and Crossref, the canonical layout, the checks
    Authors {
        #[command(subcommand)]
        action: AuthorsCommand,
    },
    /// Install the git pre-commit hook that runs the base check
    InstallHooks {
        /// Replace a pre-commit hook this command did not write
        #[arg(long)]
        force: bool,
    },
}

#[derive(Args)]
struct DigitiseArgs {
    /// The paper folder under papers/, or its card key
    folder: String,
    /// WPD export(s): JSON project or CSV
    #[arg(required = true, value_name = "FIGURE.json|FIGURE.csv")]
    files: Vec<PathBuf>,
    /// PDF page index of the figure
    #[arg(long)]
    page: i64,
    /// The record type; y is `g` (gvalue), `k` (rate), `energy` (beam) or `amount`
    #[arg(long = "type", value_parser = literarthur_core::digitise::TYPES)]
    kind: String,
    /// The condition holding the x value
    #[arg(long = "x", value_parser = literarthur_core::records::CONDITIONS)]
    x_name: String,
    #[arg(long)]
    x_unit: String,
    #[arg(long)]
    y_unit: String,
    /// Figure name, e.g. 'Fig. 35' (default: the file's stem)
    #[arg(long)]
    figure: Option<String>,
    #[arg(long, default_value = "main", value_parser = literarthur_core::records::SOURCES)]
    source: String,
    /// Import only this dataset (repeatable; default all)
    #[arg(long = "dataset")]
    datasets: Vec<String>,
    /// Text of the records, as the type needs it (default: the dataset's name)
    #[arg(long)]
    species: Option<String>,
    #[arg(long)]
    reaction: Option<String>,
    #[arg(long)]
    particle: Option<String>,
    #[arg(long)]
    note: Option<String>,
    /// Nominal x value (repeatable): a point read within 1% of the file's x range of it is recorded at it
    #[arg(long, allow_negative_numbers = true)]
    snap_x: Vec<f64>,
    /// Replace a digitised/ file that has other content
    #[arg(long)]
    force: bool,
}

#[derive(Subcommand)]
enum RecordsCommand {
    /// Check records.yaml files against the schema (no card key or page check: `literarthur check` adds them); prints `ERROR <file>: <error>` lines (exit 1 when there are some)
    Validate {
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
    },
    /// Parse a records.yaml (`-`: standard input) and print it as JSON: {"errors", "schema_version", "records": [{"line", "fields": [[key, value], ...]}]}
    Parse {
        #[arg(value_name = "FILE|-")]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum BuildCommand {
    /// Write INDEX.md from the cards
    Index,
    /// Write library.bib from the cards, keeping the fields of the current file the cards lack
    Bib {
        /// For one paper, let its card's value win over library.bib for these fields (comma-separated)
        #[arg(long, num_args = 2, value_names = ["KEY", "FIELDS"], action = clap::ArgAction::Set)]
        card_wins: Option<Vec<String>>,
    },
    /// Write records.sqlite and records.sql from every records.yaml, the cards' authors and authors.toml
    Db,
    /// Upgrade every records.yaml to the current schema (rewritten canonically: comments are lost)
    Migrate,
    /// Rebuild a paper's .lite.md (and .si.lite.md) from its assets/ocr.json (else the PDF store's copy) and corrections.yaml
    Lite {
        /// The paper folder (its name, or its path papers/<folder>, which also gives the root)
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        folder: Option<PathBuf>,
        /// Rebuild every paper folder that holds a card.md
        #[arg(long)]
        all: bool,
        /// Overwrite a text that differs from the rebuild apart from page markers and corrections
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
enum ApikeysCommand {
    /// Which keys are set, and where from (never the value)
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Store a key in the OS keyring; the value is read from standard input (a hidden prompt on a terminal)
    Set {
        #[arg(value_parser = KEY_NAMES)]
        name: String,
    },
    /// Remove a key from the OS keyring
    Clear {
        #[arg(value_parser = KEY_NAMES)]
        name: String,
    },
}

const KEY_NAMES: [&str; 2] = [apikeys::KEYS[0].name, apikeys::KEYS[1].name];

#[derive(Args)]
struct CrossrefOpts {
    /// Do not read or write the response cache
    #[arg(long)]
    no_cache: bool,
    /// Whose machine settings to read (default: this computer)
    #[arg(long)]
    machine: Option<String>,
}

#[derive(Subcommand)]
enum CrossrefCommand {
    /// The pool in use, the Contact e-mail, the key's source (never the key)
    Status {
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        opts: CrossrefOpts,
    },
    /// One uncached request; checks the pool Crossref reports in its x-api-pool header
    Test {
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        opts: CrossrefOpts,
    },
    /// A work's metadata as JSON (trimmed unless --full)
    Work {
        doi: String,
        /// The whole Crossref record, not the trimmed fields
        #[arg(long)]
        full: bool,
        #[command(flatten)]
        opts: CrossrefOpts,
    },
    /// Candidate works for a title
    Search {
        #[arg(allow_hyphen_values = true)]
        title: String,
        #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..))]
        rows: u32,
        #[command(flatten)]
        opts: CrossrefOpts,
    },
    /// A work's BibTeX
    Bibtex {
        doi: String,
        #[command(flatten)]
        opts: CrossrefOpts,
    },
}

#[derive(Subcommand)]
enum AuthorsCommand {
    /// Propose ORCIDs, affiliations and full names from OpenAlex and Crossref; writes nothing
    Fetch {
        /// Only this card author name
        #[arg(long)]
        author: Option<String>,
        #[arg(long)]
        json: bool,
        /// Do not read or write the Crossref response cache
        #[arg(long)]
        no_cache: bool,
    },
    /// Rewrite authors.toml in its canonical layout
    Dump,
    /// Check authors.toml (exit 1 on an error)
    Validate,
}

#[derive(Subcommand)]
enum OpenalexCommand {
    /// One uncached request; reports whether OpenAlex accepts the API key
    Test {
        #[arg(long)]
        json: bool,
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

/// A key value from standard input: a hidden prompt on a terminal, else everything piped in.
fn key_value() -> Result<String, String> {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return rpassword::prompt_password("Key (hidden): ").map_err(|e| format!("cannot read the key: {e}"));
    }
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).map_err(|e| format!("cannot read standard input: {e}"))?;
    Ok(s)
}

/// `apikeys status|set|clear`; an error prints as `error: ...` (exit 1), as apikeys.py did.
fn run_apikeys(action: &ApikeysCommand) -> u8 {
    let keys = Keys::system();
    let done = match action {
        ApikeysCommand::Status { json: true } => Ok(keys.status().dumps() + "\n"),
        ApikeysCommand::Status { json: false } => Ok(keys.status_text()),
        ApikeysCommand::Set { name } => {
            #[cfg(target_os = "linux")]
            eprintln!("literarthur: warning: on Linux the key is kept in the kernel keyring (keyutils), which is lost at reboot; prefer the environment variable");
            key_value().and_then(|v| keys.store(name, &v)).and_then(|()| keys.status_of(name)).map(|st| st.dumps() + "\n")
        }
        ApikeysCommand::Clear { name } => keys.clear(name).and_then(|()| keys.status_of(name)).map(|st| st.dumps() + "\n"),
    };
    match done {
        Ok(text) => {
            print!("{text}");
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// `digitise`: prints what it did (exit 0), `error: ...` on standard error otherwise (exit 1; 2 for
/// an unknown paper or a text option that does not go with the type).
fn run_digitise(root: &std::path::Path, a: &DigitiseArgs) -> u8 {
    let args = digitise::Args {
        folder: a.folder.clone(),
        files: a.files.clone(),
        page: a.page,
        kind: a.kind.clone(),
        x_name: a.x_name.clone(),
        x_unit: a.x_unit.clone(),
        y_unit: a.y_unit.clone(),
        figure: a.figure.clone(),
        source: a.source.clone(),
        datasets: a.datasets.clone(),
        species: a.species.clone(),
        reaction: a.reaction.clone(),
        particle: a.particle.clone(),
        note: a.note.clone(),
        snap_x: a.snap_x.clone(),
        force: a.force,
    };
    match digitise::run(root, &args) {
        Ok((added, skipped)) => {
            println!("{}", digitise::summary(added, skipped));
            0
        }
        Err(digitise::Error::Usage(m)) => {
            eprintln!("error: {m}");
            2
        }
        Err(digitise::Error::Failed(m)) => {
            eprintln!("error: {m}");
            1
        }
    }
}

fn run_crossref(cli: &Cli, action: &CrossrefCommand) -> Result<u8, Failure> {
    let (command, opts) = match action {
        CrossrefCommand::Status { json, opts } => (crossref::Command::Status { json: *json }, opts),
        CrossrefCommand::Test { json, opts } => (crossref::Command::Test { json: *json }, opts),
        CrossrefCommand::Work { doi, full, opts } => (crossref::Command::Work { doi: doi.clone(), full: *full }, opts),
        CrossrefCommand::Search { title, rows, opts } => (crossref::Command::Search { title: title.clone(), rows: *rows }, opts),
        CrossrefCommand::Bibtex { doi, opts } => (crossref::Command::Bibtex { doi: doi.clone() }, opts),
    };
    let machine = opts.machine.clone().unwrap_or_else(settings::machine_name);
    let ctx = crossref::Context::system(root_of(cli)?, machine, !opts.no_cache);
    Ok(crossref::run(&command, &ctx, &mut std::io::stdout().lock(), &mut std::io::stderr().lock()))
}

/// `authors fetch|dump|validate`, printing as authors.py did (exit 1 on a malformed authors.toml).
fn run_authors(root: PathBuf, action: &AuthorsCommand) -> u8 {
    let out = &mut std::io::stdout().lock();
    match action {
        AuthorsCommand::Fetch { author, json, no_cache } => {
            let ctx = crossref::Context::system(root.clone(), settings::machine_name(), !no_cache);
            let openalex_root = net::api_root(openalex::API_ENV, openalex::API_ROOT);
            authors::run_fetch(&root, author.as_deref(), *json, &ctx, &openalex_root, out, &mut std::io::stderr().lock())
        }
        AuthorsCommand::Dump => authors::run_dump(&root, out),
        AuthorsCommand::Validate => authors::run_validate(&root, out),
    }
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
        Command::Apikeys { .. }
        | Command::Crossref { .. }
        | Command::Openalex { .. }
        | Command::Build { .. }
        | Command::Authors { .. }
        | Command::Digitise(_)
        | Command::Check { .. }
        | Command::Records { .. } => {
            unreachable!("handled in main")
        }
        Command::InstallHooks { force } => println!("installed {}", hooks::install(&root, *force)?.display()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // These print as the scripts they replace did, with their own exit codes (crossref: 3 for a DOI
    // not on Crossref; the tests: 1 for a failed check; build: 1 when nothing was written).
    let code = match &cli.command {
        Command::Build { action: BuildCommand::Lite { folder, all, force } } => {
            let target = match folder {
                Some(f) if !*all => build::lite::Target::Folder(f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                _ => build::lite::Target::All,
            };
            // as build.py: a folder given as papers/<folder> names the root, unless --root does
            let parent = folder.as_ref().and_then(|f| f.parent()).filter(|p| p.file_name().is_some_and(|n| n == "papers"));
            let root = match (&cli.root, parent) {
                (None, Some(papers)) => Ok(papers.parent().map(PathBuf::from).unwrap_or_default()),
                _ => root_of(&cli),
            };
            Some(root.map_err(Failure::from).map(|root| build::lite::run(&root, &target, *force, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())))
        }
        Command::Build { action } => Some(root_of(&cli).map_err(Failure::from).map(|root| {
            let out = &mut std::io::stdout().lock();
            match action {
                BuildCommand::Index => build::index::run(&root, out, &mut std::io::stderr().lock()),
                BuildCommand::Bib { card_wins } => {
                    let wins = card_wins.as_ref().map(|v| (v[0].as_str(), build::bib::split_fields(&v[1])));
                    build::bib::run(&root, wins.as_ref().map(|(k, f)| (*k, f.as_slice())), out, &mut std::io::stderr().lock())
                }
                BuildCommand::Db => build::db::run(&root, out),
                BuildCommand::Migrate => build::migrate::run(&root, literarthur_core::records::MIGRATIONS, literarthur_core::records::SCHEMA_VERSION, out),
                BuildCommand::Lite { .. } => unreachable!("handled above"),
            }
        })),
        Command::Digitise(a) => Some(root_of(&cli).map_err(Failure::from).map(|root| run_digitise(&root, a))),
        Command::Check { paper, new, json } => Some(root_of(&cli).map_err(Failure::from).map(|root| {
            let options = check::Options { paper: paper.clone(), new: new.clone(), json: *json };
            check::run(&root, &options, &mut std::io::stdout().lock())
        })),
        Command::Records { action: RecordsCommand::Validate { files } } => Some(Ok(records::run_validate(files, &mut std::io::stdout().lock()))),
        Command::Records { action: RecordsCommand::Parse { file } } => {
            Some(Ok(records::run_parse(file, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())))
        }
        Command::Authors { action } => Some(root_of(&cli).map_err(Failure::from).map(|root| run_authors(root, action))),
        Command::Apikeys { action } => Some(Ok(run_apikeys(action))),
        Command::Crossref { action } => Some(run_crossref(&cli, action)),
        Command::Openalex { action: OpenalexCommand::Test { json } } => {
            let root = net::api_root(openalex::API_ENV, openalex::API_ROOT);
            Some(Ok(openalex::run(*json, &Keys::system(), &net::Https::new(), &root, &mut std::io::stdout().lock())))
        }
        _ => None,
    };
    if let Some(code) = code {
        return match code {
            Ok(c) => ExitCode::from(c),
            Err(e) => {
                eprintln!("literarthur: {}", e.message);
                ExitCode::from(e.code)
            }
        };
    }
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("literarthur: {}", e.message);
            ExitCode::from(e.code)
        }
    }
}
