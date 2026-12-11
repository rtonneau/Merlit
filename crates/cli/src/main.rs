//! `literarthur`: the command-line tool of the LiterArthur knowledge base.
//!
//! Install it once per machine with `cargo install --path crates/cli` (`dashboard/install.ps1`
//! does it) so that `literarthur` is on `PATH`. Every command takes the Data root from `--data`,
//! else `LITERARTHUR_DATA`, else `data_root` in the User config (`literarthur settings set-data
//! <path>` writes it); see `literarthur_cli::dataroot`.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use literarthur_cli::apikeys::{self, Keys};
use literarthur_cli::{authors, build, check, crossref, dataroot, dedup, digitise, figures, flatten, hooks, ingest, issue, mcp, net, ocr, openalex, page, records, review, semantic, settings};

#[derive(Parser)]
#[command(name = "literarthur", version = literarthur_cli::VERSION, about = "The LiterArthur knowledge-base tool")]
struct Cli {
    /// The Data root, the folder that holds the base (default: LITERARTHUR_DATA, else data_root of the User config; see `settings`)
    #[arg(long, global = true, alias = "root")]
    data: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the User config path, the Data root, the state dir and this machine's settings (`settings set-data <path>` names the Data root)
    Settings {
        /// The machine whose settings to read (default: this computer, upper-cased)
        #[arg(long)]
        machine: Option<String>,
        #[command(subcommand)]
        action: Option<SettingsCommand>,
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
    /// Refresh the Vector cache (embed the new or changed cards and passages); --full rebuilds it
    Embed {
        /// Forget the model's vectors first and embed everything
        #[arg(long)]
        full: bool,
    },
    /// Papers ranked by meaning for a query (refreshes the Vector cache first)
    Semantic {
        query: String,
        /// Also fuse the BM25 term ranking (Hybrid search)
        #[arg(long)]
        hybrid: bool,
        /// Papers to print
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Skip the reranker (the cross-encoder that reorders the top 30 candidate texts)
        #[arg(long)]
        no_rerank: bool,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
    },
    /// Recall@5, recall@10, MRR and time per search of the semantic-search question set, with and without the reranker (refreshes the Vector cache first)
    SemanticEval {
        /// The question file (default: eval/semantic-questions.yaml in the repository)
        #[arg(long)]
        file: Option<PathBuf>,
        /// Evaluate Hybrid search instead of Semantic search
        #[arg(long)]
        hybrid: bool,
        /// Report the search without the reranker only
        #[arg(long)]
        no_rerank: bool,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// The papers whose cards are nearest to a paper's card (refreshes the Vector cache first)
    Related {
        /// The paper's key from its card (e.g. Chappuis_2024)
        key: String,
        /// Papers to print
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Print the result as JSON
        #[arg(long)]
        json: bool,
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
    /// The digiplot link: a paper's figures as a digiplot Working project
    Figures {
        #[command(subcommand)]
        action: FiguresCommand,
    },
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
    /// Convert scientific PDFs to Markdown with the Mistral OCR API (paper folder, lite text, figures, references; exit 3: a duplicate)
    #[command(long_about = OCR_HELP)]
    Ocr(ocr::Args),
    /// Trim converted Markdown for reading: running headers and footers, back matter; writes <name>_lite.md next to each file
    TrimMd {
        /// Markdown files
        #[arg(required = true, value_name = "FILE.md")]
        files: Vec<PathBuf>,
    },
    /// Ingest runs (the Dashboard's Add papers) and the scan of the PDFs to ingest
    Ingest {
        #[command(subcommand)]
        action: IngestCommand,
    },
    /// The task runner: list, generate, run a batch of queued tasks, accept or reject its work
    Tasks {
        #[command(subcommand)]
        action: TasksCommand,
    },
    /// The Dashboard link's MCP server on stdin and stdout (mcp-hub starts it): tools that see and move
    /// the user's open Dashboard tab, search and read the base, and change it through the Dashboard
    /// server, Publish and runs only after the user's click. LITERARTHUR_DASHBOARD_URL gives the server
    /// (default http://127.0.0.1:7878; only http://127.0.0.1:<port> or http://localhost:<port>).
    /// The semantic tools read the Data root (--data, LITERARTHUR_DATA or the User config); the hint
    /// given when the server is down names it.
    Mcp,
    /// Install the git pre-commit hook that runs the base check
    InstallHooks {
        /// Replace a pre-commit hook this command did not write
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum SettingsCommand {
    /// Write data_root in the User config: the Data root of every command that gets no --data and no LITERARTHUR_DATA
    SetData {
        /// The Data root folder
        path: PathBuf,
    },
}

const OCR_HELP: &str = "Convert scientific PDFs to Markdown with the Mistral OCR API.

Each PDF argument is a file, a wildcard pattern the command expands itself (\"papers/*.pdf\" works in
PowerShell too) or a folder (the *.pdf files directly inside it). Each PDF goes to <stem>/ next to it
(or PARENT/<stem>/ with -o): <stem>.lite.md (the text to read), not_to_use/<stem>.pdf and the full
not_to_use/<stem>.md, assets/img-* (figures), assets/references.md, assets/references.bib (resolved on
Crossref through the shared client; --no-resolve, --no-cache) and assets/ocr.json (the raw response;
--from-json rebuilds from it without calling Mistral). The PDF, the folder and the text are then renamed
<year>_<Author>_<keywords> (--no-rename keeps the name). A converted PDF is not converted again
(--force redoes the OCR, --from-json --force rebuilds for free). --si converts a paper's supplement
into its folder (<stem>.si.lite.md, assets/ocr.si.json, not_to_use/<stem>.si.pdf).

Duplicate guard: in a papers/ folder with cards, the first 3 pages are OCR'd first and compared with
the base; a match stops there (exit 3, --allow-duplicate converts anyway). Nothing is billed before
the PDF, the output folder and the API key are checked. The paid response is saved next to the PDF
until the output is written; an error after the OCR names the --from-json command that rebuilds it.
--dry-run previews every action with no network and no write. This command never writes to the PDF
store (that is `literarthur ingest store`).

The Mistral API key: MISTRAL_API_KEY, else the OS keyring (service mistral, user api_key; store it
with: python -m keyring set mistral api_key). Not needed with --from-json. Exit 0 ok, 1 a PDF failed,
2 usage error, 3 a duplicate.";

#[derive(Subcommand)]
enum IngestCommand {
    /// List the PDFs to ingest (loose papers, supplements) with page counts, OCR cost and duplicate checks
    Scan {
        /// PDF paths (relative to the root or absolute); default every loose PDF in papers/
        #[arg(value_name = "TARGET")]
        targets: Vec<String>,
        /// USD per 1000 pages
        #[arg(long, default_value_t = ingest::DEFAULT_RATE)]
        rate: f64,
        /// Print one JSON object instead of tables (the Dashboard's scan)
        #[arg(long)]
        json: bool,
    },
    /// Write a status file for these PDFs and print its path
    New {
        #[arg(required = true, value_name = "PDF")]
        pdfs: Vec<String>,
        #[arg(long, default_value_t = ingest::DEFAULT_BUDGET)]
        budget: f64,
    },
    /// Run the queued entries of a status file, one headless agent per PDF
    Run {
        status: PathBuf,
        /// USD per PDF
        #[arg(long, default_value_t = ingest::DEFAULT_BUDGET)]
        budget: f64,
        #[arg(long, default_value = "claude")]
        claude: String,
        /// Seconds per PDF
        #[arg(long, default_value_t = ingest::DEFAULT_TIMEOUT)]
        timeout: u64,
    },
    /// Set the state, step, folder or error of one entry of a status file; prints the entry
    Mark {
        status: PathBuf,
        #[arg(allow_negative_numbers = true)]
        index: i64,
        #[arg(long, value_parser = ingest::STATES)]
        state: Option<String>,
        #[arg(long)]
        step: Option<String>,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long)]
        error: Option<String>,
    },
    /// Move a paper's PDF to the PDF store and copy its ocr.json there (never overwrites)
    Store {
        folder: String,
        /// The supplement's PDF and ocr.si.json
        #[arg(long)]
        si: bool,
    },
    /// Move a duplicate's new folder out of the base, to `duplicates/` in the state folder
    Duplicate { folder: String },
}

#[derive(Subcommand)]
enum TasksCommand {
    /// List tasks
    List,
    /// Create queued tasks (and open issues) from decided issues, loose PDFs and `literarthur check` failures
    Generate {
        /// From the decided issues only
        #[arg(long, conflicts_with = "issue")]
        issues: bool,
        /// From this one issue (a path, or a file name under issues/)
        #[arg(long, value_name = "FILE")]
        issue: Option<String>,
    },
    /// Create queued tasks that extract records for the papers a synthesis question needs
    Backfill {
        /// A synthesis page (path or name under synthesis/), or a question
        source: String,
        /// A paper (card key or folder) to include; repeatable; required with a bare question
        #[arg(long, value_name = "KEY")]
        paper: Vec<String>,
    },
    /// Merge batch/<date>, or cherry-pick the named tasks, and mark them accepted
    Accept {
        /// Batch date, YYYY-MM-DD
        date: String,
        /// Task names (default: the whole batch)
        tasks: Vec<String>,
    },
    /// Mark the named tasks (default: every done one) of batch/<date> rejected
    Reject {
        /// Batch date, YYYY-MM-DD
        date: String,
        /// Task names (default: the whole batch)
        tasks: Vec<String>,
    },
    /// Run the queued tasks in a batch worktree
    Run {
        /// Most OCR pages this batch may spend
        #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
        ocr_cap: i64,
        /// Batch date, YYYY-MM-DD (default today)
        #[arg(long)]
        date: Option<String>,
        /// Seconds allowed per task
        #[arg(long, default_value_t = literarthur_core::tasks::DEFAULT_TIMEOUT)]
        timeout: u64,
        /// Most API dollars one task may spend
        #[arg(long = "max-budget-usd", default_value_t = literarthur_core::tasks::DEFAULT_BUDGET, allow_negative_numbers = true)]
        budget: f64,
        /// The agent program looked up on PATH
        #[arg(long, default_value = "claude", hide = true)]
        claude: String,
    },
}

/// `literarthur tasks`: prints as tasks.py did. A refusal is `error: ...` on stdout and exit 1;
/// an unexpected failure is reported on stderr (exit 1); a Ctrl-C during `run` exits 130.
fn run_tasks(root: &std::path::Path, action: &TasksCommand) -> u8 {
    use literarthur_cli::tasks::{self, Refusal};
    // the root as Python's `Path(root)` shows it (separators normalised: `D:/x` prints as `D:\x` on Windows)
    let root: &std::path::Path = &root.components().collect::<PathBuf>();
    let out = &mut std::io::stdout().lock();
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("literarthur"));
    let claude = match action {
        TasksCommand::Run { claude, .. } => claude.clone(),
        _ => "claude".into(),
    };
    let digiplot_exe = literarthur_cli::settings::load(root, &literarthur_cli::settings::machine_name()).ok().and_then(|s| s.digiplot_exe());
    let mut system = tasks::System { exe, claude, digiplot_exe };
    let result: Result<u8, Refusal> = match action {
        TasksCommand::List => Ok(tasks::list(root, out)),
        TasksCommand::Generate { issues, issue } => tasks::generate::generate(root, *issues, issue.as_deref(), &mut system, out, &mut std::io::stderr().lock()),
        TasksCommand::Backfill { source, paper } => tasks::generate::backfill(root, source, paper, out).map_err(Refusal::from),
        TasksCommand::Accept { date, tasks: names } => tasks::accept::accept(root, date, names, &mut system, out),
        TasksCommand::Reject { date, tasks: names } => tasks::accept::reject(root, date, names, &mut system, out),
        TasksCommand::Run { ocr_cap, date, timeout, budget, .. } => {
            tasks::proc::install_interrupt_handler();
            // the log's first line names the runner, so a batch run by a stale install shows it
            let _ = writeln!(out, "literarthur {} ({})", literarthur_cli::VERSION, system.exe.display());
            let options = tasks::run::Options { ocr_cap: *ocr_cap, date: date.clone(), timeout: *timeout, budget: *budget };
            tasks::run::run(root, &options, &mut system, out).map_err(Refusal::from)
        }
    };
    tasks::finish(result, out, &mut std::io::stderr().lock())
}

fn posix(p: &std::path::Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// `literarthur ingest`: errors print `error: ...` on stdout, exit 1, as ingest.py did.
fn run_ingest(root: &std::path::Path, action: &IngestCommand) -> u8 {
    let root = &ocr::resolve(root);
    let out = &mut std::io::stdout().lock();
    let rooted = |p: &PathBuf| if p.is_absolute() { p.clone() } else { root.join(p) };
    // a folder that is not one plain name could reach outside papers/: a usage error
    if let IngestCommand::Store { folder, .. } | IngestCommand::Duplicate { folder } = action {
        if !ingest::plain_folder(folder) {
            println!("error: {}", ingest::not_plain(folder));
            return 2;
        }
    }
    let result: Result<u8, String> = match action {
        IngestCommand::Scan { targets, rate, json } => {
            let store = ingest::machine_pdf_store(root);
            ingest::scan(root, targets, *rate, *json, store.as_deref(), out, &mut std::io::stderr().lock());
            Ok(0)
        }
        IngestCommand::New { pdfs, budget } => ingest::new_status(root, pdfs, *budget, None).map(|p| {
            println!("{}", posix(p.strip_prefix(root).unwrap_or(&p)));
            0
        }),
        IngestCommand::Run { status, budget, claude, timeout } => {
            if *budget <= 0.0 {
                Err("--budget must be > 0".into())
            } else {
                ingest::run(root, &rooted(status), *budget, claude, *timeout, &mut ingest::Claude, out)
            }
        }
        IngestCommand::Mark { status, index, state, step, folder, error } => {
            ingest::mark(&rooted(status), *index, state.as_deref(), step.as_deref(), folder.as_deref(), error.as_deref()).map(|e| {
                println!("{}", e.dumps());
                0
            })
        }
        IngestCommand::Store { folder, si } => ingest::store(root, folder, *si, ingest::machine_pdf_store(root).as_deref()).map(|lines| {
            println!("{}", lines.join("\n"));
            0
        }),
        IngestCommand::Duplicate { folder } => ingest::duplicate(root, folder).map(|d| {
            println!("moved to {}", posix(d.strip_prefix(root).unwrap_or(&d)));
            0
        }),
    };
    result.unwrap_or_else(|e| {
        println!("error: {e}");
        1
    })
}

#[derive(Subcommand)]
enum FiguresCommand {
    /// List the OCR images of a paper (main text and supplement): id, page, size, caption and current tag
    List {
        /// The paper folder under papers/, or its card key
        paper: String,
        #[arg(long)]
        json: bool,
    },
    /// Tag an image of a paper as a digitisable plot (add or update its figures.yaml entry), and/or mark the paper's figures screened; validates, writes and rebuilds records.sql and records.sqlite
    Tag {
        /// The paper folder under papers/, or its card key
        paper: String,
        /// The image (img-3 or img-3.jpeg; si-img-3 for the supplement); omit with --screened
        id: Option<String>,
        /// The figure's name, e.g. "Fig. 3"
        #[arg(long, requires = "id")]
        name: Option<String>,
        #[arg(long, requires = "id", value_parser = literarthur_core::figures::KINDS)]
        kind: Option<String>,
        /// The record type the y axis could feed, else none
        #[arg(long, requires = "id", value_parser = literarthur_core::figures::HINTS)]
        hint: Option<String>,
        /// Panel labels, comma separated
        #[arg(long, requires = "id", value_delimiter = ',')]
        panels: Option<Vec<String>>,
        /// The text the image belongs to
        #[arg(long, requires = "id", value_parser = literarthur_core::records::SOURCES)]
        source: Option<String>,
        /// Set `screened` to today: every figure of the paper was looked at (also with none tagged)
        #[arg(long)]
        screened: bool,
    },
    /// Create queued tasks: with --tag, one per paper whose figures were not screened yet; with --digitise, one per paper with tagged figures that have no Digitisation
    Tasks {
        /// Tag the figures of each such paper
        #[arg(long, required_unless_present = "digitise", conflicts_with = "digitise")]
        tag: bool,
        /// Digitise the tagged figures (and panels) of each such paper with digiplot
        #[arg(long)]
        digitise: bool,
        /// Only this paper (card key or folder); repeatable
        #[arg(long, value_name = "KEY")]
        paper: Vec<String>,
    },
    /// Build or complete digiplot/<folder>.digiplot/ in the state folder (see `settings`): one Figure per tagged image (per panel) of figures.yaml, a 300 dpi crop of the PDF page with its metadata pre-filled; only missing Figures are added
    Prepare {
        /// The paper folder under papers/, or its card key
        paper: String,
        /// Only these figures of figures.yaml, by image id (img-3 or img-3.jpeg); default all
        ids: Vec<String>,
    },
    /// Prepare the Working project, then start the digiplot window on it (digiplot_exe of the machine settings, control port 7994); with figure ids, say which Figure to pick
    Open {
        /// The paper folder under papers/, or its card key
        paper: String,
        /// The figure of figures.yaml to pick in the window (img-3 or img-3.jpeg); default all
        ids: Vec<String>,
    },
    /// Import a Figure's saved digitisation from the Working project: its Export, Overlay, figure.json and crop go to digitised/, its points become unverified records when the metadata names a record type, and a `digitised` block is written in figures.yaml; then records.sql and records.sqlite are rebuilt. A repeat of the same points changes nothing; changed points replace the block and retire its records (refused when one is verified or cited by a synthesis page, unless --force)
    Import {
        /// The paper folder under papers/, or its card key
        paper: String,
        /// The figure of figures.yaml (img-3 or img-3.jpeg)
        id: String,
        /// The panel, for a figure whose entry lists panels
        #[arg(long)]
        panel: Option<String>,
        #[arg(long, default_value = "manual", value_parser = literarthur_core::figures::METHODS)]
        method: String,
        /// Who digitised it (default: agent for --method auto, else user)
        #[arg(long)]
        by: Option<String>,
        /// What the x axis is: a record condition for a Figure with a record type, any text otherwise (default: the metadata x condition)
        #[arg(long = "x", value_name = "QUANTITY")]
        x: Option<String>,
        /// The note of the block and its records (default: the metadata note)
        #[arg(long)]
        note: Option<String>,
        /// Nominal x value (repeatable) a point read within 1% of the x range of it is recorded at, besides the metadata's
        #[arg(long, allow_negative_numbers = true)]
        snap_x: Vec<f64>,
        /// Replace the records of a verified or cited Digitisation, and a digitised/ file of another one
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
    /// Where to write the move manifest (default: flatten-manifest-<time>.json in the state folder)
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
    dataroot::resolve(cli.data.as_deref())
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

/// `flatten` runs on a base that has no `papers/` yet: its root is the Data root as any command's.
fn flatten_root(cli: &Cli) -> Result<PathBuf, Failure> {
    root_of(cli).map_err(Failure::from)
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
    // `settings set-data` needs no Data root: it is how one is named.
    if let Command::Settings { action: Some(SettingsCommand::SetData { path }), .. } = &cli.command {
        let written = dataroot::set_data_root(path)?;
        println!("data_root = {} (in {})", written.display(), dataroot::config_path()?.display());
        return Ok(());
    }
    let root = root_of(cli)?;
    match &cli.command {
        Command::Settings { machine, .. } => {
            let machine = machine.as_ref().map(|m| m.trim().to_uppercase()).unwrap_or_else(settings::machine_name);
            let report = settings::report(&root, &machine)?;
            println!("User config: {}", dataroot::config_path()?.display());
            println!("Data root: {}", root.display());
            println!("State dir: {}", dataroot::state_dir()?.display());
            println!("State of this Data root: {}", dataroot::state_root(&root)?.display());
            print!("Machine settings: {report}");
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
        Command::Embed { full } => semantic::embed(&root, *full, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())?,
        Command::Semantic { query, hybrid, limit, no_rerank, json } => {
            semantic::search(&root, query, *hybrid, *limit, !*no_rerank, *json, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())?
        }
        Command::SemanticEval { file, hybrid, no_rerank, json } => {
            let file = file.clone().unwrap_or_else(|| root.join("eval").join("semantic-questions.yaml"));
            semantic::eval(&root, &file, *hybrid, !*no_rerank, *json, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())?
        }
        Command::Related { key, limit, json } => semantic::related(&root, key, *limit, *json, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())?,
        Command::Page { key, page, png, si } => {
            print!("{}", page::run(&root, &settings::machine_name(), key, *page, *png, *si)?.report());
        }
        Command::Figures { action: FiguresCommand::List { paper, json } } => {
            print!("{}", figures::list_report(&figures::list_images(&root, &settings::machine_name(), paper)?, *json));
        }
        Command::Figures { action: FiguresCommand::Tag { paper, id, name, kind, hint, panels, source, screened } } => {
            let args = figures::TagArgs {
                paper: paper.clone(),
                id: id.clone(),
                name: name.clone(),
                kind: kind.clone(),
                hint: hint.clone(),
                panels: panels.clone(),
                source: source.clone(),
                screened: *screened,
            };
            print!("{}", figures::tag(&root, &settings::machine_name(), &args)?);
        }
        Command::Figures { action: FiguresCommand::Tasks { paper, digitise, .. } } => {
            let out = &mut std::io::stdout().lock();
            let made = if *digitise {
                literarthur_cli::tasks::generate::figures_digitise(&root, paper, out)
            } else {
                literarthur_cli::tasks::generate::figures_tag(&root, paper, out)
            };
            made.map_err(|f| format!("{f:?}"))?;
        }
        Command::Figures { action: FiguresCommand::Prepare { paper, ids } } => {
            let prepared = figures::prepare(&root, &settings::machine_name(), paper, ids)?;
            for w in &prepared.warnings {
                eprintln!("warning: {w}");
            }
            print!("{}", prepared.report());
        }
        Command::Figures { action: FiguresCommand::Open { paper, ids } } => {
            let opened = figures::open(&root, &settings::machine_name(), paper, ids, &mut |exe, args| literarthur_cli::spawn::gui(exe, args))?;
            for w in &opened.prepared.warnings {
                eprintln!("warning: {w}");
            }
            print!("{}", opened.report());
        }
        Command::Figures { action: FiguresCommand::Import { paper, id, panel, method, by, x, note, snap_x, force } } => {
            let args = figures::ImportArgs {
                paper: paper.clone(),
                id: id.clone(),
                panel: panel.clone(),
                method: method.clone(),
                by: by.clone(),
                x: x.clone(),
                note: note.clone(),
                snap_x: snap_x.clone(),
                force: *force,
            };
            print!("{}", figures::import(&root, &args)?.report());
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
        | Command::Records { .. }
        | Command::Ocr(_)
        | Command::TrimMd { .. }
        | Command::Ingest { .. }
        | Command::Tasks { .. }
        | Command::Mcp => {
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
            let root = match (&cli.data, parent) {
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
        Command::Ocr(a) => {
            // Crossref's settings and cache: the repository, when there is one
            let root = root_of(&cli).ok();
            let cache = !a.no_cache && root.is_some();
            let mut services = ocr::System::new(&root.unwrap_or_default(), cache);
            Some(Ok(ocr::run(a, &mut services, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())))
        }
        Command::TrimMd { files } => Some(ocr::trim_md(files, &mut std::io::stdout().lock()).map(|()| 0).map_err(Failure::from)),
        Command::Ingest { action } => Some(root_of(&cli).map(|root| run_ingest(&root, action)).map_err(Failure::from)),
        Command::Tasks { action } => Some(root_of(&cli).map(|root| run_tasks(&root, action)).map_err(Failure::from)),
        Command::Mcp => {
            // the Data root of the semantic tools; with none set the bridge still starts and they say so,
            // and the cause (no root, or an unreadable or malformed User config) goes to stderr
            let repo = root_of(&cli).map_err(|e| eprintln!("literarthur mcp: {e}")).ok();
            mcp::serve(repo);
            Some(Ok(0))
        }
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
