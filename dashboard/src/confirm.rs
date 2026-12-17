//! Confirm requests (glossary; ADR 0008): the protected actions an agent asks for over the
//! Dashboard link, which run only when the user accepts them in the tab that shows them. The
//! bookkeeping (one at a time, pending to running once, expiry, pause, a lost tab) is link.rs's;
//! this module says what each kind shows, what it rests on, and what it runs.
//!
//! `POST /api/link/confirm` (agent-facing) takes `{"action": <kind>, ...}`:
//!
//! | action | fields | what runs once accepted |
//! |---|---|---|
//! | `ingest` | `pdfs`: Loose PDFs (`papers/<name>.pdf`, `papers/<folder>/<name>.pdf`) | starting an Ingest run, at the budget per PDF of the settings |
//! | `batch` | `ocr_cap` (optional: the settings' `default_ocr_cap`, else 0) | starting a Batch of the Selection |
//! | `ruling` | `issue`, `text` (the agent's draft) | the Ruling, with the text the user left in the dialog |
//! | `done` | `issue` | Mark done |
//! | `tag_rename` | `tag`, `name` | renaming the tag (every card that uses it) |
//! | `tag_remove` | `tag` | removing the tag (from every card that uses it) |
//! | `author_rename` | `author`, `name`, `merge` (true to merge into an existing author) | renaming or merging the author |
//! | `collection_remove` | `collection` (its id) | deleting the Collection and every one inside it; the papers stay |
//!
//! What runs is the Dashboard button's own code, checks and all-or-nothing behaviour included
//! (lib.rs, the `*_locked` functions), with the parameters fixed when it was asked (the budget and
//! the OCR cap included). Only a Ruling's text can change: the tab sends the text the user left.
//!
//! What the tab shows (`preview`) and a fingerprint of what it rests on, the content of the files
//! included, are read under the write lock when it is asked. When the user accepts it they are read
//! again under that lock, and the action runs before the lock is let go: a difference ends the
//! request as `stale` and nothing runs. The write lock serialises the Dashboard's own writes only:
//! another program (an editor, git, a shell, the launchers of an Ingest run or a Batch and their
//! agents, a sync client) can still change a file between the check and the action's own reads.

use std::collections::hash_map::{DefaultHasher, RandomState};
use std::hash::{BuildHasher, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Path as UrlPath, State},
    http::StatusCode,
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};

use crate::link::{self, Changed, Confirm, ConfirmState, Link, Outcome};
use crate::log::{self, LogSource};
use crate::{authors, collections, dto, error, ingest, issues, settings, tags, tasks, AppState};

/// Largest body of a request or of an answer: a Ruling's text of `RULING_MAX` characters fits,
/// whatever they are (JSON escapes one in at most 12 bytes).
const BODY_MAX: usize = 256 * 1024;
/// Longest Ruling text, in characters.
const RULING_MAX: usize = 20_000;
/// Longest tag or author name: short enough that a summary holding two of them is never cut
/// (`link::SUMMARY_MAX`; `ask` checks the summary too). A Collection's name, which comes from the file,
/// is cut to it in the summary; the panel's body shows it whole.
const NAME_MAX: usize = 60;
/// Longest issue id: more than any `file_issue` makes (`YYYY-MM-DD_` + a slug of at most 60
/// characters + a `-N` suffix), and a summary holds one only. Also that of a Collection's id.
const ISSUE_MAX: usize = 100;
/// Longest PDF path (shown in the panel's body only).
const PATH_MAX: usize = 300;
/// Most PDFs one Ingest run request may name.
const PDFS_MAX: usize = 200;

/// The kinds, as `action` names them.
pub const ACTIONS: [&str; 8] =
    ["ingest", "batch", "ruling", "done", "tag_rename", "tag_remove", "author_rename", "collection_remove"];

/// What the agent asked for, with what is fixed when it is asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// `budget`: per PDF, from the settings when it is asked.
    Ingest {
        pdfs: Vec<String>,
        budget: Option<f64>,
    },
    /// `ocr_cap`: the agent's, else the settings' default when it is asked.
    Batch {
        ocr_cap: Option<u32>,
    },
    /// `draft`: the agent's text, which the dialog starts from.
    Ruling {
        issue: String,
        draft: String,
    },
    Done {
        issue: String,
    },
    TagRename {
        tag: String,
        name: String,
    },
    TagRemove {
        tag: String,
    },
    AuthorRename {
        author: String,
        name: String,
        merge: bool,
    },
    /// `collection`: its id.
    CollectionRemove {
        collection: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IngestAsk {
    pdfs: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchAsk {
    #[serde(default)]
    ocr_cap: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulingAsk {
    issue: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueAsk {
    issue: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagRenameAsk {
    tag: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagAsk {
    tag: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorAsk {
    author: String,
    name: String,
    #[serde(default)]
    merge: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CollectionAsk {
    collection: String,
}

fn fields<T: DeserializeOwned>(rest: Value) -> Result<T, String> {
    serde_json::from_value(rest).map_err(|e| e.to_string())
}

/// A character the panel could not show as itself: it is invisible, or it hides, joins or reorders
/// the text around it. Unicode format characters (Cf: bidi controls and isolates, zero-width
/// characters, the soft hyphen, tag characters ...), the line and paragraph separators, combining
/// and variation selectors, the Hangul and other blank fillers, private-use characters and
/// noncharacters. Control characters (Cc) are refused by the callers; confirm.js `visible` shows
/// the same set (keep them alike).
pub fn hidden(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD | 0x034F | 0x061C | 0x070F | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x2800 | 0x3164
            | 0xFEFF | 0xFFA0 | 0x110BD | 0x110CD
            | 0x0600..=0x0605
            | 0x06DD
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x206F
            | 0xFE00..=0xFE0F
            | 0xFDD0..=0xFDEF
            | 0xFFF0..=0xFFFB
            | 0xE000..=0xF8FF
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
            | 0xF0000..=0x10FFFF
    ) || (c as u32 & 0xFFFE) == 0xFFFE
}

/// Why `text` cannot be shown as itself: a control character (but those `allowed`) or a hidden one.
pub(crate) fn unseen(what: &str, text: &str, allowed: &[char]) -> Result<(), String> {
    match text.chars().find(|c| (c.is_control() && !allowed.contains(c)) || hidden(*c)) {
        Some(c) => Err(format!(
            "\"{what}\" holds U+{:04X}, a control, format or invisible character the Dashboard does not show; leave it out",
            c as u32
        )),
        None => Ok(()),
    }
}

/// `text` from a file with the characters `unseen` refuses as their codes, as the panel shows them
/// (confirm.ts `visible`): a summary is also shown in the activity list and in the tabs' notices.
fn visible(text: &str) -> String {
    let shown = |c: char| if c.is_control() || hidden(c) { format!("⟦U+{:04X}⟧", c as u32) } else { c.to_string() };
    text.chars().map(shown).collect()
}

/// A name the request gives: not empty, not too long, nothing hidden in it.
fn name(what: &str, value: &str) -> Result<(), String> {
    limited(what, value, NAME_MAX)
}

fn limited(what: &str, value: &str, max: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("\"{what}\" is empty"))
    } else if value.chars().count() > max {
        Err(format!("\"{what}\" is longer than {max} characters"))
    } else {
        unseen(what, value, &[])
    }
}

/// A Ruling's text, with its line breaks as `\n`; Err when it is too long or holds a character
/// other than a line break or a tab that the Dashboard would not show (checked when it is asked
/// and on the text the user accepts).
pub fn ruling_text(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n");
    if text.chars().count() > RULING_MAX {
        return Err(format!("the text is longer than {RULING_MAX} characters"));
    }
    unseen("text", &text, &['\n', '\t'])?;
    Ok(text)
}

impl Request {
    /// The request an agent's body asks for. Err: why it is not one (unknown action or field, a
    /// missing or empty one).
    pub fn parse(mut body: Map<String, Value>) -> Result<Request, String> {
        let action = match body.remove("action") {
            Some(Value::String(a)) => a,
            Some(_) => return Err("\"action\" must be a string".into()),
            None => return Err(format!("\"action\" is missing; it is one of {}", ACTIONS.join(", "))),
        };
        let rest = Value::Object(body);
        let request = match action.as_str() {
            "ingest" => {
                let a: IngestAsk = fields(rest)?;
                if a.pdfs.len() > PDFS_MAX {
                    return Err(format!("at most {PDFS_MAX} PDFs in one Ingest run"));
                }
                for (n, pdf) in a.pdfs.iter().enumerate() {
                    limited("pdfs", pdf, PATH_MAX)?;
                    if a.pdfs[..n].contains(pdf) {
                        return Err(format!("{pdf} is listed twice"));
                    }
                }
                Request::Ingest { pdfs: a.pdfs, budget: None }
            }
            "batch" => Request::Batch { ocr_cap: fields::<BatchAsk>(rest)?.ocr_cap },
            "ruling" => {
                let a: RulingAsk = fields(rest)?;
                limited("issue", &a.issue, ISSUE_MAX)?;
                Request::Ruling { issue: a.issue, draft: ruling_text(&a.text)? }
            }
            "done" => {
                let a: IssueAsk = fields(rest)?;
                limited("issue", &a.issue, ISSUE_MAX)?;
                Request::Done { issue: a.issue }
            }
            "tag_rename" => {
                let a: TagRenameAsk = fields(rest)?;
                name("tag", &a.tag)?;
                name("name", &a.name)?;
                Request::TagRename { tag: a.tag, name: a.name }
            }
            "tag_remove" => {
                let a: TagAsk = fields(rest)?;
                name("tag", &a.tag)?;
                Request::TagRemove { tag: a.tag }
            }
            "author_rename" => {
                let a: AuthorAsk = fields(rest)?;
                name("author", &a.author)?;
                name("name", &a.name)?;
                Request::AuthorRename { author: a.author, name: a.name, merge: a.merge }
            }
            "collection_remove" => {
                let a: CollectionAsk = fields(rest)?;
                limited("collection", &a.collection, ISSUE_MAX)?;
                Request::CollectionRemove { collection: a.collection }
            }
            other => return Err(format!("unknown action {other:?}; it is one of {}", ACTIONS.join(", "))),
        };
        Ok(request)
    }

    pub fn action(&self) -> &'static str {
        match self {
            Request::Ingest { .. } => "ingest",
            Request::Batch { .. } => "batch",
            Request::Ruling { .. } => "ruling",
            Request::Done { .. } => "done",
            Request::TagRename { .. } => "tag_rename",
            Request::TagRemove { .. } => "tag_remove",
            Request::AuthorRename { .. } => "author_rename",
            Request::CollectionRemove { .. } => "collection_remove",
        }
    }

    /// What it is about, before anything is read: for the activity list.
    fn label(&self) -> String {
        match self {
            Request::Ingest { pdfs, .. } => format!("start an Ingest run of {}", count(pdfs.len(), "PDF")),
            Request::Batch { .. } => "start a Batch".into(),
            Request::Ruling { issue, .. } => format!("a Ruling on issue {issue}"),
            Request::Done { issue } => format!("Mark done issue {issue}"),
            Request::TagRename { tag, name } => format!("rename tag {tag} to {}", name.trim()),
            Request::TagRemove { tag } => format!("remove tag {tag}"),
            Request::AuthorRename { author, name, .. } => format!("rename author {author} to {name}"),
            Request::CollectionRemove { collection } => format!("delete collection {collection}"),
        }
    }

    /// One line: what it does, from what it shows.
    fn summary(&self, preview: &Value) -> String {
        let cards = || count(preview["cards"].as_array().map_or(0, Vec::len), "card");
        match self {
            Request::Ingest { pdfs, budget } => format!(
                "start an Ingest run of {}, at most USD {} each",
                count(pdfs.len(), "PDF"),
                budget.unwrap_or(settings::DEFAULT_INGEST_BUDGET)
            ),
            Request::Batch { ocr_cap } => {
                let tasks = preview["tasks"].as_array().map_or(&[][..], Vec::as_slice);
                let before = tasks.iter().filter(|t| t["selected"] == false).count();
                let queued = if before > 0 { format!(" ({before} queued already)") } else { String::new() };
                format!(
                    "start a Batch of {}{queued}, OCR page cap {}",
                    count(tasks.len(), "task"),
                    ocr_cap.unwrap_or(0)
                )
            }
            Request::Ruling { issue, .. } => format!("a Ruling on issue {issue}"),
            Request::Done { issue } => format!("Mark done issue {issue}"),
            Request::TagRename { tag, name } => format!("rename tag {tag} to {} ({})", name.trim(), cards()),
            Request::TagRemove { tag } => format!("remove tag {tag} ({})", cards()),
            Request::AuthorRename { .. } => {
                let (from, into) = (preview["author"].as_str().unwrap_or(""), preview["name"].as_str().unwrap_or(""));
                if preview["merge"].is_null() {
                    format!("rename author {from} to {into} ({})", cards())
                } else {
                    format!("merge author {from} into {into} ({})", cards())
                }
            }
            Request::CollectionRemove { .. } => {
                let gone = preview["collections"].as_array().map_or(&[][..], Vec::as_slice);
                let name = gone.first().and_then(|c| c["name"].as_str()).unwrap_or("");
                let inside = match gone.len().saturating_sub(1) {
                    0 => String::new(),
                    n => format!(" and the {} inside it", count(n, "collection")),
                };
                format!("delete collection '{}'{inside}", link::bounded(visible(name), NAME_MAX))
            }
        }
    }

    /// Fix what the settings give it when it is asked: the Ingest budget, the default OCR cap.
    fn fix(&mut self, st: &AppState) -> Result<(), Refusal> {
        match self {
            Request::Ingest { budget, .. } => {
                let s = settings::load(&st.root, &st.machine)
                    .map_err(|e| no(error(StatusCode::INTERNAL_SERVER_ERROR, e)))?;
                *budget = Some(s.ingest_budget());
            }
            Request::Batch { ocr_cap } if ocr_cap.is_none() => {
                // As the Tasks view's pre-fill.
                let s = settings::load(&st.root, &st.machine).ok();
                *ocr_cap = Some(s.and_then(|s| s.default_ocr_cap).unwrap_or(0));
            }
            _ => {}
        }
        Ok(())
    }

    /// What the tabs reload once it is done.
    fn changed(&self, summary: &str, preview: &Value) -> Changed {
        let views: &'static [&'static str] = match self {
            // "Ingest": the Library's Add papers panel reads the run's status again.
            Request::Ingest { .. } => &["Library", "Ingest"],
            Request::Batch { .. } => &["Tasks", "Issues"],
            Request::Ruling { .. } | Request::Done { .. } => &["Issues"],
            Request::TagRename { .. } | Request::TagRemove { .. } => &["Library", "Tags"],
            Request::AuthorRename { .. } => &["Library", "Authors"],
            Request::CollectionRemove { .. } => &["Library"],
        };
        let papers = preview["cards"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["folder"].as_str().map(str::to_string))
            .collect();
        Changed { what: format!("the user confirmed: {summary}"), views, papers }
    }
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

// ---- What it rests on ----

/// A fingerprint of what a preview rests on: two SipHash sums, keyed at random once per run, so
/// that no file can be made to match another without the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest([u64; 2]);

struct Digester([DefaultHasher; 2]);

impl Digester {
    fn new(kind: &str) -> Self {
        static KEYS: OnceLock<[RandomState; 2]> = OnceLock::new();
        let keys = KEYS.get_or_init(|| [RandomState::new(), RandomState::new()]);
        let mut d = Digester([keys[0].build_hasher(), keys[1].build_hasher()]);
        d.text(kind);
        d
    }

    fn write(&mut self, bytes: &[u8]) {
        for h in &mut self.0 {
            h.write(bytes);
        }
    }

    fn num(&mut self, n: u64) {
        self.write(&n.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.num(bytes.len() as u64);
        self.write(bytes);
    }

    fn text(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }

    /// A file's content, read in parts (a PDF may be large); a missing or unreadable file too.
    fn file(&mut self, path: &Path) {
        match std::fs::File::open(path) {
            Ok(mut f) => {
                self.num(1);
                let mut buf = vec![0u8; 64 * 1024];
                let mut total = 0u64;
                loop {
                    match f.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            self.write(&buf[..n]);
                            total += n as u64;
                        }
                        Err(e) => {
                            self.text(&format!("unreadable: {:?}", e.kind()));
                            break;
                        }
                    }
                }
                self.num(total);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.num(0),
            Err(e) => {
                self.num(2);
                self.text(&format!("{:?}", e.kind()));
            }
        }
    }

    /// Files read already: their paths and contents (None: missing).
    fn files(&mut self, files: &[(PathBuf, Option<Vec<u8>>)]) {
        self.num(files.len() as u64);
        for (path, bytes) in files {
            self.text(&path.display().to_string());
            match bytes {
                Some(b) => {
                    self.num(1);
                    self.bytes(b);
                }
                None => self.num(0),
            }
        }
    }

    fn finish(&self) -> Digest {
        Digest([self.0[0].finish(), self.0[1].finish()])
    }
}

/// The answer the action itself would give to a request it refuses (boxed: it is large).
type Refusal = Box<Response>;

fn no(res: Response) -> Refusal {
    Box::new(res)
}

/// What the tab shows and the fingerprint of what that rests on.
struct Prepared {
    preview: Value,
    digest: Digest,
}

/// A request as it was asked: what runs, what it showed, what that rested on.
#[derive(Debug)]
pub struct Plan {
    request: Request,
    preview: Value,
    digest: Digest,
}

/// An issue's file text and what the dialog shows of it. `unreadable`: the status the action
/// answers a file that is not UTF-8 with (a Ruling 422, Mark done 409).
fn read_issue(st: &AppState, id: &str, unreadable: StatusCode) -> Result<(String, dto::IssuePreview), Refusal> {
    let Some(path) = issues::issue_path(&st.root, id) else {
        return Err(no(error(StatusCode::NOT_FOUND, "no such issue")));
    };
    let bytes = std::fs::read(&path).map_err(|e| no(error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())))?;
    let doc = String::from_utf8(bytes).map_err(|_| no(error(unreadable, "the issue file is not UTF-8")))?;
    let issue =
        issues::parse_issue(id, &doc).map_err(|m| no(error(unreadable, format!("the issue cannot be read: {m}"))))?;
    let shown = dto::IssuePreview {
        body: issue.body,
        decision: issue.decision,
        id: issue.id,
        paper: issue.paper,
        severity: issue.severity,
        status: issue.status,
        title: issue.title,
    };
    Ok((doc, shown))
}

/// What `request` shows, and what that rests on; with the write lock held. Err: the answer the
/// action itself would give now (it would be refused).
fn prepare(st: &AppState, request: &Request, today: &str) -> Result<Prepared, Refusal> {
    let mut d = Digester::new(request.action());
    let root = st.root.as_path();
    let preview = match request {
        Request::Ingest { pdfs, budget } => {
            let budget = budget.unwrap_or(settings::DEFAULT_INGEST_BUDGET);
            if let Some(busy) = st.maintenance.blocks("the Ingest run") {
                return Err(no(busy));
            }
            let entries =
                ingest::check_start(root, pdfs, &st.ingest, &st.batch).map_err(|e| no(crate::ingest_error(e)))?;
            d.num(budget.to_bits());
            let mut rows = vec![];
            for (pdf, entry) in pdfs.iter().zip(&entries) {
                let path = root.join(pdf);
                d.text(pdf);
                d.file(&path);
                let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
                rows.push(dto::IngestPdf {
                    bytes,
                    kind: entry["kind"].as_str().unwrap_or_default().to_string(),
                    pdf: pdf.clone(),
                    target: entry["target"].as_str().map(str::to_string),
                });
            }
            dto::to_value(&dto::IngestPreview { budget, budget_total: budget * pdfs.len() as f64, pdfs: rows })
        }
        Request::Batch { ocr_cap } => {
            let cap = ocr_cap.unwrap_or(0);
            if let Some(busy) = st.maintenance.blocks("the Batch") {
                return Err(no(busy));
            }
            if tasks::slot_alive(&st.ingest) {
                return Err(no(error(StatusCode::CONFLICT, crate::BATCH_INGEST_LIVE)));
            }
            if tasks::slot_alive(&st.batch) {
                let busy = "a batch started from this dashboard is still running; wait for it to end";
                return Err(no(error(StatusCode::CONFLICT, busy)));
            }
            // Everything the launcher runs after Start: the Selection and the tasks queued already.
            let plan = tasks::batch_preview(root, today, cap).map_err(|e| no(crate::start_error(e)))?;
            d.text(&plan.date);
            d.num(u64::from(cap));
            for (rel, bytes) in &plan.files {
                d.text(rel);
                d.bytes(bytes);
            }
            let total: u64 = plan.tasks.iter().map(|t| t.ocr_pages).sum();
            let within: u64 = plan.tasks.iter().filter(|t| t.runs).map(|t| t.ocr_pages).sum();
            dto::to_value(&dto::BatchPreview {
                date: plan.date,
                ocr_cap: cap,
                ocr_pages: within,
                ocr_pages_total: total,
                tasks: plan.tasks,
            })
        }
        Request::Ruling { issue, draft } => {
            let (doc, shown) = read_issue(st, issue, StatusCode::UNPROCESSABLE_ENTITY)?;
            // The checks of a ruling, on the draft (the text the user leaves is checked again).
            issues::apply_ruling(&doc, draft, "0000-00-00")
                .map_err(|m| no(error(StatusCode::UNPROCESSABLE_ENTITY, m)))?;
            d.text(issue);
            d.text(&doc);
            dto::to_value(&dto::RulingPreview { draft: draft.clone(), issue: shown })
        }
        Request::Done { issue } => {
            let (doc, shown) = read_issue(st, issue, StatusCode::CONFLICT)?;
            issues::apply_done(&doc).map_err(|m| no(error(StatusCode::CONFLICT, m)))?;
            d.text(issue);
            d.text(&doc);
            dto::to_value(&dto::DonePreview { issue: shown })
        }
        Request::TagRename { tag, name } => {
            let live = ingest::is_live(root, &st.ingest);
            let planned = tags::preview_rename(root, live, tag, name).map_err(|e| no(crate::tag_error(e)))?;
            d.files(&planned.files);
            dto::to_value(&dto::TagRenamePreview {
                cards: planned.cards,
                name: name.trim().to_string(),
                tag: tag.clone(),
            })
        }
        Request::TagRemove { tag } => {
            let live = ingest::is_live(root, &st.ingest);
            let planned = tags::preview_remove(root, live, tag).map_err(|e| no(crate::tag_error(e)))?;
            d.files(&planned.files);
            dto::to_value(&dto::TagRemovePreview { cards: planned.cards, tag: tag.clone() })
        }
        Request::AuthorRename { author, name, merge } => {
            let live = ingest::is_live(root, &st.ingest);
            let planned =
                authors::preview_rename(root, live, author, name, *merge).map_err(|e| no(crate::author_error(e)))?;
            d.files(&planned.files);
            dto::to_value(&dto::AuthorRenamePreview {
                author: authors::normalise(author),
                cards: planned.cards,
                merge: planned.merge,
                name: authors::normalise(name),
            })
        }
        Request::CollectionRemove { collection } => {
            // The whole file, read before what is shown: a change between the two ends the request.
            d.file(&root.join(merlit_core::collections::FILE));
            let gone = collections::preview_delete(root, collection).map_err(|(status, why)| no(error(status, why)))?;
            dto::to_value(&dto::CollectionRemovePreview { collections: gone })
        }
    };
    Ok(Prepared { preview, digest: d.finish() })
}

/// Run what `request` asks for, as the Dashboard's button does; with the write lock held.
fn execute(st: &AppState, request: &Request, text: Option<&str>, today: &str, stamp: &str) -> Response {
    match request {
        Request::Ingest { pdfs, budget } => crate::ingest_start_locked(
            st,
            pdfs,
            budget.unwrap_or(settings::DEFAULT_INGEST_BUDGET),
            stamp,
            LogSource::Agent,
        ),
        Request::Batch { ocr_cap } => crate::start_tasks_locked(st, ocr_cap.unwrap_or(0), today, LogSource::Agent),
        // The text the user left in the dialog; `accept` makes sure there is one.
        Request::Ruling { issue, .. } => crate::ruling_locked(st, issue, text.unwrap_or_default(), today),
        Request::Done { issue } => crate::done_locked(st, issue),
        Request::TagRename { tag, name } => {
            crate::tag_locked(st, |root, b, live| tags::update(root, b, live, tag, Some(name), None), StatusCode::OK)
        }
        Request::TagRemove { tag } => {
            crate::tag_locked(st, |root, b, live| tags::remove(root, b, live, tag), StatusCode::OK)
        }
        Request::AuthorRename { author, name, merge } => crate::author_locked(st, |root, b, live| {
            let body = authors::Update { name: Some(name.clone()), merge: *merge, ..authors::Update::default() };
            authors::update(root, b, live, author, &body)
        }),
        Request::CollectionRemove { collection } => collections::delete_locked(st, collection),
    }
}

/// The top-level parts of a preview that differ between `before` and `now`.
fn differences(before: &Value, now: &Value) -> String {
    let (Some(a), Some(b)) = (before.as_object(), now.as_object()) else {
        return "what it shows".into();
    };
    let mut keys: Vec<&str> = a.keys().chain(b.keys()).map(String::as_str).collect();
    keys.sort_unstable();
    keys.dedup();
    let changed: Vec<&str> = keys.into_iter().filter(|k| a.get(*k) != b.get(*k)).collect();
    if changed.is_empty() {
        "what it shows".into()
    } else {
        format!("its {}", changed.join(", "))
    }
}

// ---- Routes ----

#[derive(Clone)]
struct Ctx {
    app: AppState,
    link: Arc<Link>,
}

/// A request refused before it is shown: listed, and answered.
fn refused(link: &Link, label: &str, status: StatusCode, reason: impl Into<String>) -> Response {
    let reason = reason.into();
    link.record(format!("confirm: {label}"), Outcome::Refused, reason.clone());
    error(status, reason)
}

/// `POST /api/link/confirm`: show a Confirm request in the target tab. 200 with the request
/// (`state: "pending"`), else `{"error"}`: 409 (no tab, one waits, the action would be refused
/// now), 423 (paused), 404 / 422 (what it names, or the body), 400 / 413 / 415 (the body).
async fn ask(State(cx): State<Ctx>, body: Result<Json<Map<String, Value>>, JsonRejection>) -> Response {
    let body = match body {
        Ok(Json(body)) => body,
        Err(_) if cx.link.paused() => return error(StatusCode::LOCKED, link::PAUSED_REASON),
        Err(e) => return error(e.status(), e.body_text()),
    };
    // The activity list shows it before anything is checked: plain characters only.
    let named: String = body
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .chars()
        .take(40)
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '?' })
        .collect();
    let request = match Request::parse(body) {
        Ok(r) => r,
        Err(why) => return refused(&cx.link, &named, StatusCode::UNPROCESSABLE_ENTITY, why),
    };
    let label = request.label();
    if let Err(e) = cx.link.can_confirm() {
        return refused(&cx.link, &label, e.status, e.reason);
    }
    let app = cx.app.clone();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let prepared = tokio::task::spawn_blocking(move || {
        let _guard = app.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut request = request;
        request.fix(&app)?;
        let prepared = prepare(&app, &request, &today)?;
        Ok::<_, Refusal>((request, prepared))
    })
    .await;
    let (request, prepared) = match prepared {
        Ok(Ok(done)) => done,
        Ok(Err(res)) => {
            let (res, why) = link::with_reason(*res).await;
            cx.link.record(format!("confirm: {label}"), Outcome::Refused, why);
            return res;
        }
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    let summary = request.summary(&prepared.preview);
    // Shown whole, in the panel and in the activity list.
    if summary.chars().count() > link::SUMMARY_MAX {
        let why =
            format!("what it does is longer than {} characters, too long to show whole: {summary}", link::SUMMARY_MAX);
        return refused(&cx.link, &label, StatusCode::UNPROCESSABLE_ENTITY, why);
    }
    let action = request.action();
    let preview = prepared.preview.clone();
    let plan = Arc::new(Plan { request, preview: prepared.preview, digest: prepared.digest });
    match cx.link.open_confirm(plan, action, summary.clone(), preview) {
        Ok(confirm) => {
            let (link, id, wait) = (cx.link.clone(), confirm.id.clone(), cx.link.confirm_timeout());
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                link.expire_confirm(&id);
            });
            Json(confirm).into_response()
        }
        Err(e) => refused(&cx.link, &summary, e.status, e.reason),
    }
}

/// `GET /api/link/confirm/{id}`: the request, with its state.
async fn read(State(cx): State<Ctx>, UrlPath(id): UrlPath<String>) -> Response {
    match cx.link.confirm(&id) {
        Some(c) => Json(c).into_response(),
        None => error(StatusCode::NOT_FOUND, link::CONFIRM_UNKNOWN_REASON),
    }
}

/// The tab's answer. `tab`: the tab that answers; `text`: a Ruling's text, as the user left it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    tab: String,
    #[serde(default)]
    text: Option<String>,
}

/// `POST /api/link/confirm/{id}/accept` (tab only): run the request, once. 200 with the request as
/// it ended (`done`, `failed` or `stale`); 409 when it does not wait (any more) or another tab
/// shows it, 404 for no such request, 422 for a missing or wrong text (it still waits then).
async fn accept(
    State(cx): State<Ctx>,
    UrlPath(id): UrlPath<String>,
    body: Result<Json<Answer>, JsonRejection>,
) -> Response {
    let answer = match body {
        Ok(Json(answer)) => answer,
        Err(e) => return error(e.status(), e.body_text()),
    };
    let Some(shown) = cx.link.confirm(&id) else {
        return error(StatusCode::NOT_FOUND, link::CONFIRM_UNKNOWN_REASON);
    };
    // Checked before it is taken: a text that cannot be saved leaves it waiting.
    let ruling = matches!(shown.plan.request, Request::Ruling { .. });
    let text = match (&answer.text, ruling) {
        (None, true) => {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "a Ruling is saved with its text: the text the user left");
        }
        (Some(text), true) => {
            let text = match ruling_text(text) {
                Ok(text) => text,
                Err(why) => return error(StatusCode::UNPROCESSABLE_ENTITY, why),
            };
            if let Err(why) = issues::check_ruling(&text) {
                return error(StatusCode::UNPROCESSABLE_ENTITY, why);
            }
            Some(text)
        }
        (Some(_), false) => return error(StatusCode::UNPROCESSABLE_ENTITY, "only a Ruling takes a text"),
        (None, false) => None,
    };
    let taken = match cx.link.take_confirm(&id, &answer.tab) {
        Ok(c) => c,
        Err((status, why)) => return error(status, why),
    };
    // In a task of its own: it runs to its end and is recorded also when the tab stops waiting.
    let task = tokio::spawn(run(cx.link.clone(), cx.app.clone(), taken, text));
    match task.await {
        Ok(ended) => {
            // The tab's click ran what the agent asked for: the Log says so.
            let outcome = match ended.state {
                ConfirmState::Done => log::LogOutcome::Done,
                ConfirmState::Failed => log::LogOutcome::Failed,
                _ => log::LogOutcome::Refused,
            };
            let note = log::Note {
                name: Some(format!("Confirmed for the agent: {}", ended.summary)),
                source: Some(LogSource::Agent),
                outcome: Some((outcome, ended.reason.clone())),
            };
            log::noted(Json(ended).into_response(), note)
        }
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// `POST /api/link/confirm/{id}/reject` (tab only).
async fn reject(
    State(cx): State<Ctx>,
    UrlPath(id): UrlPath<String>,
    body: Result<Json<Answer>, JsonRejection>,
) -> Response {
    let answer = match body {
        Ok(Json(answer)) => answer,
        Err(e) => return error(e.status(), e.body_text()),
    };
    if answer.text.is_some() {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "a rejection takes no text");
    }
    match cx.link.reject_confirm(&id, &answer.tab) {
        Ok(c) => Json(c).into_response(),
        Err((status, why)) => error(status, why),
    }
}

/// Ends the running request as failed if the task stops before it records the end.
struct Unfinished {
    link: Arc<Link>,
    id: String,
    armed: bool,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.armed {
            let why = "it stopped before it ended; it may or may not have run".to_string();
            self.link.finish_confirm(&self.id, ConfirmState::Failed, why, Value::Null, None);
        }
    }
}

enum Checked {
    /// The action would be refused now.
    Refused(Refusal),
    /// What it showed has changed: which part.
    Changed(String),
    /// It ran: the action's answer.
    Ran(Response),
}

/// Check the accepted request again and run it, with the write lock held throughout; record how
/// it ended.
async fn run(link: Arc<Link>, app: AppState, confirm: Confirm, text: Option<String>) -> Confirm {
    let mut unfinished = Unfinished { link: link.clone(), id: confirm.id.clone(), armed: true };
    let plan = confirm.plan.clone();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let checked = tokio::task::spawn_blocking(move || {
        let _guard = app.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        match prepare(&app, &plan.request, &today) {
            Err(res) => Checked::Refused(res),
            Ok(now) if now.preview != plan.preview => Checked::Changed(differences(&plan.preview, &now.preview)),
            Ok(now) if now.digest != plan.digest => Checked::Changed("the content of a file it rests on".into()),
            Ok(_) => Checked::Ran(execute(&app, &plan.request, text.as_deref(), &today, &stamp)),
        }
    })
    .await;
    let (state, reason, result) = match checked {
        Ok(Checked::Ran(res)) => {
            let status = res.status();
            let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap_or_default();
            if status.is_success() {
                let result = serde_json::from_slice(&bytes)
                    .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
                (ConfirmState::Done, String::new(), result)
            } else {
                (ConfirmState::Failed, link::error_text(&bytes), Value::Null)
            }
        }
        Ok(Checked::Refused(res)) => {
            let (_, why) = link::with_reason(*res).await;
            (ConfirmState::Stale, format!("it can no longer run as it was shown: {why}; nothing ran"), Value::Null)
        }
        Ok(Checked::Changed(what)) => (
            ConfirmState::Stale,
            format!("{what} changed since it was asked; nothing ran. Ask again to show the user the new state"),
            Value::Null,
        ),
        Err(e) => (
            ConfirmState::Failed,
            format!("the check or the action stopped: {e}; it may or may not have run"),
            Value::Null,
        ),
    };
    let changed =
        (state == ConfirmState::Done).then(|| confirm.plan.request.changed(&confirm.summary, &confirm.preview));
    unfinished.armed = false;
    link.finish_confirm(&confirm.id, state, reason, result, changed).unwrap_or(confirm)
}

/// The Confirm request routes. The caller adds the Host / Origin guard, `note_agent` and
/// `agent_gate`.
pub fn routes(app: AppState, link: Arc<Link>) -> Router {
    let agent_facing = Router::new()
        .route("/api/link/confirm", post(ask).layer(DefaultBodyLimit::max(BODY_MAX)))
        .route("/api/link/confirm/{id}", get(read))
        .route_layer(from_fn_with_state(link.clone(), link::refuse_while_paused));
    let tab = Router::new()
        .route("/api/link/confirm/{id}/accept", post(accept).layer(DefaultBodyLimit::max(BODY_MAX)))
        .route("/api/link/confirm/{id}/reject", post(reject))
        .route_layer(from_fn_with_state(link.clone(), link::tab_only));
    agent_facing.merge(tab).with_state(Ctx { app, link })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::tests::{base, json_, open_tab, post_, raw_, send, snapshot, soon, status_of, waiting, Channel};
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use serde_json::json;
    use std::fs;
    use std::time::{Duration, Instant};

    /// A test base with the app on it, a link whose requests wait as long as asked, and stub
    /// launchers that only note each run in `.stubs/<name>.ran`. Dropping it removes the base.
    struct Bed {
        root: PathBuf,
        app: Router,
    }

    impl Drop for Bed {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
            let _ = fs::remove_dir_all(self.root.with_extension("origin.git"));
        }
    }

    fn stub(root: &Path, name: &str) -> tasks::Launcher {
        let dir = root.join(".stubs");
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join(format!("{name}.py"));
        fs::write(
            &script,
            "import pathlib, sys\nwith open(pathlib.Path(__file__).with_suffix('.ran'), 'a') as f:\n    f.write(' '.join(sys.argv[1:]) + '\\n')\n",
        )
        .unwrap();
        tasks::Launcher { program: "python".into(), args: vec![script.display().to_string()] }
    }

    /// The runs a stub noted, once it has noted `n` of them (it runs detached), or after 20 s.
    fn runs(root: &Path, name: &str, n: usize) -> Vec<String> {
        let file = root.join(".stubs").join(format!("{name}.ran"));
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let lines: Vec<String> =
                fs::read_to_string(&file).unwrap_or_default().lines().map(str::to_string).collect();
            if lines.len() >= n || Instant::now() > deadline {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn bed(name: &str, wait: Duration) -> Bed {
        let root = base(&format!("confirm-{name}"));
        // the stubs folder is not base content: git ignores it
        fs::write(root.join(".gitignore"), ".scratch/\n.stubs/\n").unwrap();
        // a task file the check takes (the launcher skips one it rejects)
        fs::write(root.join("tasks/t1.md"), task("done", 0)).unwrap();
        let link = Arc::new(Link::with_confirm_timeout(wait));
        let generator = tasks::Launcher {
            program: "python".into(),
            args: vec![root.join("tools/generate.py").display().to_string()],
        };
        let app = crate::app_with_link(root.clone(), stub(&root, "batch"), stub(&root, "ingest"), generator, link);
        Bed { root, app }
    }

    const LONG: Duration = Duration::from_secs(600);

    fn ask_(body: Value) -> HttpRequest<Body> {
        json_("POST", "/api/link/confirm", Some(body), true)
    }

    /// The tab's answer (a tab never marks its requests as an agent's).
    fn answer_(id: &str, verb: &str, body: Value) -> HttpRequest<Body> {
        json_("POST", &format!("/api/link/confirm/{id}/{verb}"), Some(body), false)
    }

    async fn ask_ok(bed: &Bed, body: Value) -> Value {
        let (st, v) = send(&bed.app, ask_(body.clone())).await;
        assert_eq!(st, StatusCode::OK, "{body}: {v}");
        assert_eq!(v["state"], "pending");
        v
    }

    /// The request, as the agent reads it.
    async fn read_(bed: &Bed, id: &str) -> Value {
        let (st, v) = send(&bed.app, json_("GET", &format!("/api/link/confirm/{id}"), None, true)).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        v
    }

    /// Read the request until it is in `state`.
    async fn until_state(bed: &Bed, id: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let v = read_(bed, id).await;
            if v["state"] == state {
                return v;
            }
            assert!(Instant::now() < deadline, "never {state}: {v}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn file(bed: &Bed, rel: &str) -> String {
        fs::read_to_string(bed.root.join(rel)).unwrap()
    }

    /// The events of `tab` up to a state whose `confirm` matches `want`; none may be a `confirm`
    /// event when `shown_none`.
    async fn until_confirm(tab: &mut Channel, want: impl Fn(&Value) -> bool, shown_none: bool) -> Value {
        loop {
            let (name, data) = tab.next().await.expect("an event");
            assert!(!(shown_none && name == "confirm"), "{data}");
            if name == "state" && want(&data["confirm"]) {
                return data;
            }
        }
    }

    /// Wait for the Ingest run a stub launcher stands for to end, so that writes are open again.
    async fn ingest_ended(bed: &Bed) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while send(&bed.app, json_("GET", "/api/ingest/status", None, false)).await.1["live"] == true {
            assert!(Instant::now() < deadline, "the stub run did not end");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    // scenario: agent-link/One request at a time
    // scenario: agent-link/Pause ends what waits
    // scenario: agent-link/No open Dashboard refuses the command
    #[tokio::test]
    async fn a_request_needs_a_tab_and_no_pause_and_one_waits_at_a_time() {
        let bed = bed("ask", LONG);
        let done = json!({ "action": "done", "issue": "decided" });
        let (st, v) = send(&bed.app, ask_(done.clone())).await;
        assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!(link::NO_TAB_REASON)));
        let entry = status_of(&bed.app).await["activity"][0].clone();
        assert_eq!(
            (&entry["action"], &entry["outcome"]),
            (&json!("confirm: Mark done issue decided"), &json!("refused"))
        );

        let mut other = open_tab(&bed.app, 1).await;
        let mut target = open_tab(&bed.app, 2).await;
        let asked = ask_ok(&bed, done.clone()).await;
        let id = asked["id"].as_str().unwrap().to_string();
        assert_eq!(asked["tab"], target.id.as_str());
        assert_eq!(asked["action"], "done");
        assert_eq!(asked["summary"], "Mark done issue decided");
        assert_eq!(asked["preview"]["issue"]["id"], "decided");
        assert_eq!(asked["preview"]["issue"]["decision"], "Do it.");
        // the target tab is shown what will happen; the other tab is shown nothing
        assert_eq!(target.until("confirm").await, asked);
        let state = target.until("state").await;
        assert_eq!(state["confirm"]["id"], id.as_str());
        assert_eq!(state["confirm"]["state"], "pending");
        assert!(state["confirm"].get("preview").is_none(), "the state carries no preview");
        until_confirm(&mut other, |c| c["id"] == id.as_str(), true).await;
        // one at a time
        let (st, v) = send(&bed.app, ask_(json!({ "action": "batch" }))).await;
        assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!(link::CONFIRM_BUSY_REASON)));

        // a pause ends it, and refuses the agent
        send(&bed.app, post_("/api/link/pause")).await;
        let (st, _) = send(&bed.app, json_("GET", &format!("/api/link/confirm/{id}"), None, true)).await;
        assert_eq!(st, StatusCode::LOCKED);
        let (st, v) = send(&bed.app, json_("GET", &format!("/api/link/confirm/{id}"), None, false)).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!((&v["state"], &v["reason"]), (&json!("cancelled"), &json!(link::CONFIRM_PAUSED_REASON)));
        assert!(v["endedAt"].as_u64().unwrap() >= v["createdAt"].as_u64().unwrap());
        assert_eq!(status_of(&bed.app).await["confirm"], Value::Null);
        for by_agent in [true, false] {
            let (st, _) = send(&bed.app, json_("POST", "/api/link/confirm", Some(done.clone()), by_agent)).await;
            assert_eq!(st, StatusCode::LOCKED);
        }
        let (st, _) = send(&bed.app, answer_(&id, "accept", json!({ "tab": target.id }))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        send(&bed.app, post_("/api/link/resume")).await;
        let again = ask_ok(&bed, done).await;
        assert_ne!(again["id"], id.as_str());
        assert!(file(&bed, "issues/decided.md").contains("status: decided"), "nothing ran");
    }

    // scenario: agent-link/Only the user's accept runs it, once
    #[tokio::test]
    async fn only_the_users_accept_in_its_tab_runs_it_and_only_once() {
        let bed = bed("once", LONG);
        let mut target = open_tab(&bed.app, 2).await;
        let other = open_tab(&bed.app, 1).await;
        let asked = ask_ok(&bed, json!({ "action": "batch", "ocr_cap": 7 })).await;
        let id = asked["id"].as_str().unwrap();
        assert_eq!(
            asked["preview"],
            json!({
                "date": chrono::Local::now().format("%Y-%m-%d").to_string(),
                "tasks": [{ "name": "t1", "paper": "2099_T_p", "status": "done", "ocr_pages": 0, "selected": true, "runs": true, "skip": null }],
                "ocr_cap": 7,
                "ocr_pages": 0,
                "ocr_pages_total": 0,
            })
        );
        assert_eq!(asked["summary"], "start a Batch of 1 task, OCR page cap 7");
        let before = snapshot(&bed.root);

        // no agent may answer it, whatever it sends
        for verb in ["accept", "reject"] {
            let req = json_("POST", &format!("/api/link/confirm/{id}/{verb}"), Some(json!({ "tab": target.id })), true);
            let (st, v) = send(&bed.app, req).await;
            assert_eq!((st, &v["error"]), (StatusCode::FORBIDDEN, &json!(link::TAB_ONLY_REASON)), "{verb}");
        }
        // nor another tab, nor a tab that is not there
        for tab in [other.id.as_str(), "tab-nope"] {
            for verb in ["accept", "reject"] {
                let (st, v) = send(&bed.app, answer_(id, verb, json!({ "tab": tab }))).await;
                assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!(link::CONFIRM_OTHER_TAB_REASON)));
            }
        }
        assert_eq!(read_(&bed, id).await["state"], "pending");
        assert_eq!(snapshot(&bed.root), before, "nothing ran");

        // the tab's accepts, at once: one runs it
        let accepts: Vec<_> =
            (0..6).map(|_| waiting(&bed.app, answer_(id, "accept", json!({ "tab": target.id })))).collect();
        let mut answers = vec![];
        for a in accepts {
            answers.push(soon(a).await);
        }
        let done: Vec<&(StatusCode, Value)> = answers.iter().filter(|(st, _)| *st == StatusCode::OK).collect();
        assert_eq!(done.len(), 1, "{answers:?}");
        assert_eq!(done[0].1["state"], "done", "{:?}", done[0]);
        assert!(answers.iter().all(|(st, _)| *st == StatusCode::OK || *st == StatusCode::CONFLICT), "{answers:?}");
        assert_eq!(runs(&bed.root, "batch", 1).len(), 1);
        std::thread::sleep(Duration::from_millis(500));
        let ran = runs(&bed.root, "batch", 2);
        assert_eq!(ran.len(), 1, "the launcher ran once: {ran:?}");
        assert!(ran[0].starts_with("--ocr-cap 7 --date "), "{ran:?}");
        assert!(file(&bed, "tasks/t1.md").contains("status: queued"));
        // what the button answers is the result
        assert_eq!(read_(&bed, id).await["result"]["tasks"], json!(["t1"]));
        // and never again
        for verb in ["accept", "reject"] {
            let (st, v) = send(&bed.app, answer_(id, verb, json!({ "tab": target.id }))).await;
            assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!("this Confirm request has ended: done")));
        }
        // listed, and the tabs are told what changed
        let s = status_of(&bed.app).await;
        assert_eq!(s["confirm"], Value::Null);
        let entry = &s["activity"][0];
        assert_eq!(
            (&entry["action"], &entry["outcome"], &entry["detail"]),
            (&json!("confirm: start a Batch of 1 task, OCR page cap 7"), &json!("ok"), &json!("done"))
        );
        let change = s["changes"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(change["what"], "the user confirmed: start a Batch of 1 task, OCR page cap 7");
        assert_eq!(change["views"], json!(["Tasks", "Issues"]));
        until_confirm(&mut target, Value::is_null, false).await;
    }

    // scenario: agent-link/Request that ends runs nothing
    #[tokio::test]
    async fn a_rejected_expired_or_closed_request_runs_nothing() {
        let issue = "issues/decided.md";
        {
            let bed = bed("expired", Duration::from_millis(300));
            let mut tab = open_tab(&bed.app, 1).await;
            let before = file(&bed, issue);
            let id =
                ask_ok(&bed, json!({ "action": "done", "issue": "decided" })).await["id"].as_str().unwrap().to_string();
            until_confirm(&mut tab, |c| c["id"] == id.as_str(), false).await;
            // the tab is told when it expires
            until_confirm(&mut tab, Value::is_null, false).await;
            let v = read_(&bed, &id).await;
            assert_eq!(v["state"], "expired");
            assert!(v["reason"].as_str().unwrap().contains("did not answer"), "{v}");
            let (st, v) = send(&bed.app, answer_(&id, "accept", json!({ "tab": tab.id }))).await;
            assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!("this Confirm request has ended: expired")));
            assert_eq!(file(&bed, issue), before);
            // an unknown request
            let (st, v) = send(&bed.app, answer_("confirm-nope-1", "accept", json!({ "tab": tab.id }))).await;
            assert_eq!((st, &v["error"]), (StatusCode::NOT_FOUND, &json!(link::CONFIRM_UNKNOWN_REASON)));
            let (st, _) = send(&bed.app, json_("GET", "/api/link/confirm/confirm-nope-1", None, true)).await;
            assert_eq!(st, StatusCode::NOT_FOUND);
        }

        let bed = bed("ended", LONG);
        let before = file(&bed, issue);
        let tab = open_tab(&bed.app, 1).await;
        // rejected
        let id =
            ask_ok(&bed, json!({ "action": "done", "issue": "decided" })).await["id"].as_str().unwrap().to_string();
        let (st, v) = send(&bed.app, answer_(&id, "reject", json!({ "tab": tab.id, "text": "x" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
        let (st, v) = send(&bed.app, answer_(&id, "reject", json!({ "tab": tab.id }))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!((&v["state"], &v["reason"]), (&json!("rejected"), &json!(link::CONFIRM_REJECTED_REASON)));
        let (st, _) = send(&bed.app, answer_(&id, "accept", json!({ "tab": tab.id }))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(status_of(&bed.app).await["activity"][0]["outcome"], "refused");

        // its tab closed
        let id =
            ask_ok(&bed, json!({ "action": "done", "issue": "decided" })).await["id"].as_str().unwrap().to_string();
        let tab_id = tab.id.clone();
        drop(tab);
        let v = until_state(&bed, &id, "cancelled").await;
        assert_eq!(v["reason"], link::CONFIRM_TAB_GONE_REASON);
        let (st, _) = send(&bed.app, answer_(&id, "accept", json!({ "tab": tab_id }))).await;
        assert_eq!(st, StatusCode::CONFLICT);

        // its tab lost its channel to newer tabs
        let shown_in = open_tab(&bed.app, 1).await;
        let id =
            ask_ok(&bed, json!({ "action": "done", "issue": "decided" })).await["id"].as_str().unwrap().to_string();
        assert_eq!(read_(&bed, &id).await["tab"], shown_in.id.as_str());
        let mut newer = vec![];
        for at in 10..10 + link::MAX_CHANNELS as u64 {
            newer.push(open_tab(&bed.app, at).await);
        }
        let v = read_(&bed, &id).await;
        assert_eq!((&v["state"], &v["reason"]), (&json!("cancelled"), &json!(link::CONFIRM_TAB_GONE_REASON)));
        let (st, _) = send(&bed.app, answer_(&id, "accept", json!({ "tab": shown_in.id }))).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(file(&bed, issue), before);
    }

    // scenario: agent-link/Changed base ends the request
    #[tokio::test]
    async fn what_it_showed_is_checked_again_when_it_is_accepted() {
        let bed = bed("stale", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let accept = |id: &Value| answer_(id.as_str().unwrap(), "accept", json!({ "tab": tab.id }));
        let stale = |v: &Value, part: &str| {
            assert_eq!(v["state"], "stale", "{v}");
            assert!(v["reason"].as_str().unwrap().contains(part), "{part}: {v}");
        };

        // a Ruling: the issue changed
        let asked = ask_ok(&bed, json!({ "action": "ruling", "issue": "open", "text": "draft" })).await;
        fs::write(bed.root.join("issues/open.md"), file(&bed, "issues/open.md") + "More.\n").unwrap();
        let mine = |id: &Value| answer_(id.as_str().unwrap(), "accept", json!({ "tab": tab.id, "text": "mine" }));
        let (_, v) = send(&bed.app, mine(&asked["id"])).await;
        stale(&v, "its issue changed");
        assert!(file(&bed, "issues/open.md").contains("status: open"));
        // ... or can no longer take one
        let asked = ask_ok(&bed, json!({ "action": "ruling", "issue": "open", "text": "draft" })).await;
        fs::write(
            bed.root.join("issues/open.md"),
            file(&bed, "issues/open.md").replace("status: open", "status: done"),
        )
        .unwrap();
        let (_, v) = send(&bed.app, mine(&asked["id"])).await;
        stale(&v, "it can no longer run as it was shown: the issue is `done`, not `open`");

        // a tag rename: another card now uses the tag
        let asked = ask_ok(&bed, json!({ "action": "tag_rename", "tag": "pfas", "name": "pfoa" })).await;
        assert_eq!(asked["preview"]["cards"], json!([{ "key": "T_2099", "folder": "2099_T_p" }]));
        let other = bed.root.join("papers/2098_U_q/card.md");
        fs::write(&other, file(&bed, "papers/2098_U_q/card.md").replace("tags: [flash]", "tags: [flash, pfas]"))
            .unwrap();
        let tags_before = file(&bed, "tags.toml");
        let (_, v) = send(&bed.app, accept(&asked["id"])).await;
        stale(&v, "its cards changed");
        assert_eq!(file(&bed, "tags.toml"), tags_before);
        // a tag removal: the tag list changed
        let asked = ask_ok(&bed, json!({ "action": "tag_remove", "tag": "spare" })).await;
        fs::write(bed.root.join("tags.toml"), tags_before + "# a comment\n").unwrap();
        let (_, v) = send(&bed.app, accept(&asked["id"])).await;
        stale(&v, "the content of a file");
        assert!(file(&bed, "tags.toml").contains("spare"));

        // a Batch: the agent changed the Selection
        fs::write(bed.root.join("tasks/t2.md"), "---\nstatus: failed\npaper: 2099_T_p\n---\nbody\n").unwrap();
        let asked = ask_ok(&bed, json!({ "action": "batch" })).await;
        let select = json_("PUT", "/api/tasks/selection", Some(json!({ "tasks": ["t1", "t2"] })), true);
        assert_eq!(send(&bed.app, select).await.0, StatusCode::OK);
        let (_, v) = send(&bed.app, accept(&asked["id"])).await;
        stale(&v, "its tasks changed");
        // ... or a task file of it
        let asked = ask_ok(&bed, json!({ "action": "batch", "ocr_cap": 1 })).await;
        fs::write(bed.root.join("tasks/t2.md"), "---\nstatus: failed\npaper: 2099_T_p\n---\nother body\n").unwrap();
        let (_, v) = send(&bed.app, accept(&asked["id"])).await;
        stale(&v, "the content of a file");
        assert!(runs(&bed.root, "batch", 0).is_empty());

        // an Ingest run: the PDF was replaced by one of the same size
        let asked = ask_ok(&bed, json!({ "action": "ingest", "pdfs": ["papers/loose.pdf"] })).await;
        fs::write(bed.root.join("papers/loose.pdf"), "%PDF-1.7 y").unwrap();
        let (_, v) = send(&bed.app, accept(&asked["id"])).await;
        stale(&v, "the content of a file");
        assert!(runs(&bed.root, "ingest", 0).is_empty());

        // an author rename: a card of the author changed
        let asked = ask_ok(&bed, json!({ "action": "author_rename", "author": "Other B.", "name": "New N." })).await;
        let card = bed.root.join("papers/2099_T_p/card.md");
        fs::write(&card, file(&bed, "papers/2099_T_p/card.md").replace("A paper", "Again")).unwrap();
        let (_, v) = send(&bed.app, accept(&asked["id"])).await;
        stale(&v, "the content of a file");
        assert!(file(&bed, "papers/2099_T_p/card.md").contains("Other B."));
        // each ended as stale is listed so
        let s = status_of(&bed.app).await;
        assert!(s["activity"][0]["detail"].as_str().unwrap().starts_with("stale: "), "{}", s["activity"][0]);
        assert!(s["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| !c["what"].as_str().unwrap().starts_with("the user confirmed")));
    }

    // scenario: agent-link/Changed base ends the request
    #[tokio::test]
    async fn a_rename_that_changes_a_saved_filter_rests_on_the_collections_file() {
        let bed = bed("stale-filters", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let accept = |id: &Value| answer_(id.as_str().unwrap(), "accept", json!({ "tab": tab.id }));
        let picked = file(&bed, "collections.toml");
        let smart =
            |filter: &str| format!("{picked}\n[[collections]]\nid = \"s\"\nname = \"S\"\nfilters = {{ {filter} }}\n");
        fs::create_dir_all(bed.root.join("papers/2097_V_r")).unwrap();
        fs::write(
            bed.root.join("papers/2097_V_r/card.md"),
            file(&bed, "papers/2098_U_q/card.md").replace("U_2098", "V_2097").replace("Author A.", "Third C."),
        )
        .unwrap();
        for (request, filter) in [
            (json!({ "action": "tag_rename", "tag": "pfas", "name": "pfoa" }), "tag = \"pfas\""),
            (json!({ "action": "author_rename", "author": "Other B.", "name": "New N." }), "author = \"Other B.\""),
            (
                json!({ "action": "author_rename", "author": "Third C.", "name": "Author A.", "merge": true }),
                "author = \"Third C.\"",
            ),
        ] {
            // asked with a filter that uses the name, or before there is one: the file changes since
            for (shown, now) in [(smart(filter), smart(filter) + "# more\n"), (picked.clone(), smart(filter))] {
                fs::write(bed.root.join("collections.toml"), shown).unwrap();
                let asked = ask_ok(&bed, request.clone()).await;
                fs::write(bed.root.join("collections.toml"), now).unwrap();
                let before = snapshot(&bed.root);
                let (_, v) = send(&bed.app, accept(&asked["id"])).await;
                assert_eq!(v["state"], "stale", "{request}: {v}");
                assert!(v["reason"].as_str().unwrap().contains("the content of a file"), "{v}");
                assert_eq!(snapshot(&bed.root), before);
            }
            // a file the rename does not change does not end the request
            fs::write(bed.root.join("collections.toml"), &picked).unwrap();
            let asked = ask_ok(&bed, request.clone()).await;
            fs::write(bed.root.join("collections.toml"), format!("{picked}# more\n")).unwrap();
            assert_eq!(send(&bed.app, accept(&asked["id"])).await.1["state"], "done", "{request}");
        }
        fs::write(bed.root.join("collections.toml"), smart("tag = \"pfoa\"")).unwrap();
        let asked = ask_ok(&bed, json!({ "action": "tag_rename", "tag": "pfoa", "name": "pfas" })).await;
        assert_eq!(send(&bed.app, accept(&asked["id"])).await.1["state"], "done");
        assert!(file(&bed, "collections.toml").contains("tag = \"pfas\""));
    }

    // scenario: agent-link/Request shows what will run
    // scenario: agent-link/User edits the drafted Ruling
    #[tokio::test]
    async fn each_kind_runs_what_its_button_runs() {
        let bed = bed("kinds", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let accept = |id: &Value| answer_(id.as_str().unwrap(), "accept", json!({ "tab": tab.id }));
        async fn done(bed: &Bed, req: HttpRequest<Body>) -> Value {
            let (st, v) = send(&bed.app, req).await;
            assert_eq!((st, &v["state"]), (StatusCode::OK, &json!("done")), "{v}");
            v
        }

        // an Ingest run, at the budget of the settings
        let asked = ask_ok(&bed, json!({ "action": "ingest", "pdfs": ["papers/loose.pdf"] })).await;
        assert_eq!(
            asked["preview"],
            json!({ "pdfs": [{ "pdf": "papers/loose.pdf", "kind": "paper", "target": null, "bytes": 10 }], "budget": 3.0, "budgetTotal": 3.0 })
        );
        let v = done(&bed, accept(&asked["id"])).await;
        let status = v["result"]["status"].as_str().unwrap().to_string();
        assert!(bed.root.join(&status).is_file());
        assert_eq!(runs(&bed.root, "ingest", 1), [format!("run {status} --budget 3")]);
        let change = status_of(&bed.app).await["changes"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(change["views"], json!(["Library", "Ingest"]));
        ingest_ended(&bed).await;

        // a Ruling, saved with the text the user left
        let asked = ask_ok(&bed, json!({ "action": "ruling", "issue": "open", "text": "<b>agent</b> draft" })).await;
        assert_eq!(asked["preview"]["draft"], "<b>agent</b> draft");
        assert_eq!(asked["preview"]["issue"]["body"], "See PDF p. 1.");
        let users = json!({ "tab": tab.id, "text": "  the user's ruling\n" });
        let v = done(&bed, answer_(asked["id"].as_str().unwrap(), "accept", users)).await;
        let text = file(&bed, "issues/open.md");
        assert!(text.contains("status: decided") && text.contains(":** the user's ruling\n"), "{text}");
        assert!(!text.contains("agent"), "{text}");
        assert!(v["result"]["issue"]["decision"].as_str().unwrap().ends_with("the user's ruling"), "{v}");

        // Mark done
        let asked = ask_ok(&bed, json!({ "action": "done", "issue": "decided" })).await;
        done(&bed, accept(&asked["id"])).await;
        assert!(file(&bed, "issues/decided.md").contains("status: done"));

        // a tag rename and a removal list the cards that change, and the tabs reload them
        let asked = ask_ok(&bed, json!({ "action": "tag_rename", "tag": "pfas", "name": "pfoa" })).await;
        assert_eq!(asked["summary"], "rename tag pfas to pfoa (1 card)");
        done(&bed, accept(&asked["id"])).await;
        assert!(file(&bed, "papers/2099_T_p/card.md").contains("tags: [flash, pfoa]"));
        assert!(file(&bed, "tags.toml").contains("pfoa = "));
        let change = status_of(&bed.app).await["changes"].as_array().unwrap().last().unwrap().clone();
        assert_eq!((&change["views"], &change["papers"]), (&json!(["Library", "Tags"]), &json!(["2099_T_p"])));
        let asked = ask_ok(&bed, json!({ "action": "tag_remove", "tag": "pfoa" })).await;
        assert_eq!(asked["preview"]["cards"], json!([{ "key": "T_2099", "folder": "2099_T_p" }]));
        done(&bed, accept(&asked["id"])).await;
        assert!(file(&bed, "papers/2099_T_p/card.md").contains("tags: [flash]"));
        // the button's own refusal: a card would be left with no tag
        let (st, v) = send(&bed.app, ask_(json!({ "action": "tag_remove", "tag": "flash" }))).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");

        // an author rename, and a merge, which must be asked for as one
        let asked = ask_ok(&bed, json!({ "action": "author_rename", "author": "Other B.", "name": "New N." })).await;
        assert_eq!(asked["preview"]["merge"], Value::Null);
        assert_eq!(asked["summary"], "rename author Other B. to New N. (1 card)");
        done(&bed, accept(&asked["id"])).await;
        assert!(file(&bed, "papers/2099_T_p/card.md").contains("authors: [Author A., New N.]"));
        fs::create_dir_all(bed.root.join("papers/2097_V_r")).unwrap();
        let third = "---\nkey: V_2097\ntitle: A paper\nauthors: [Third C.]\nyear: 2097\nadded: 2026-11-20\ndoi: 10.0000/V\ntags: [flash]\ntype: article\n---\n\nBody.\n";
        fs::write(bed.root.join("papers/2097_V_r/card.md"), third).unwrap();
        let (st, v) =
            send(&bed.app, ask_(json!({ "action": "author_rename", "author": "Third C.", "name": "Author A." }))).await;
        assert_eq!(st, StatusCode::CONFLICT, "{v}");
        assert_eq!(v["merge"]["into"], "Author A.");
        let merge = json!({ "action": "author_rename", "author": "Third C.", "name": "Author A.", "merge": true });
        let asked = ask_ok(&bed, merge).await;
        assert_eq!(asked["summary"], "merge author Third C. into Author A. (1 card)");
        assert_eq!(asked["preview"]["merge"]["cards"], json!([{ "key": "V_2097", "folder": "2097_V_r" }]));
        done(&bed, accept(&asked["id"])).await;
        assert!(file(&bed, "papers/2097_V_r/card.md").contains("authors: [Author A.]"));
    }

    /// A hand-picked Collection `one` with a Smart one and another hand-picked one inside it, and `two` beside it.
    const TREE: &str = r#"[[collections]]
id = "one"
name = "One"
papers = ["2099_T_p"]

[[collections]]
id = "two"
name = "Two"
papers = ["2098_U_q"]

[[collections]]
id = "in"
name = "Inside"
parent = "one"
papers = []

[[collections]]
id = "deep"
name = "Deep"
parent = "in"
filters = { tag = "flash" }
"#;

    fn remove_(id: &str) -> Value {
        json!({ "action": "collection_remove", "collection": id })
    }

    // scenario: agent-link/Request shows what will run
    // scenario: agent-link/Only the user's accept runs it, once
    // scenario: agent-link/One request at a time
    // scenario: agent-link/Agent learns the outcome
    #[tokio::test]
    async fn a_collection_is_deleted_once_after_the_users_accept_with_all_it_showed() {
        let bed = bed("collection", LONG);
        let mut tab = open_tab(&bed.app, 1).await;
        fs::write(bed.root.join("collections.toml"), TREE).unwrap();
        let before = snapshot(&bed.root);
        // a direct delete is refused and names the Confirm request
        let (st, v) = send(&bed.app, json_("DELETE", "/api/collections/one", None, true)).await;
        assert_eq!((st, &v["error"]), (StatusCode::FORBIDDEN, &json!(link::COLLECTION_REMOVAL_REASON)));

        let asked = ask_ok(&bed, remove_("one")).await;
        assert_eq!(tab.until("confirm").await, asked);
        assert_eq!(asked["summary"], "delete collection 'One' and the 2 collections inside it");
        assert_eq!(
            asked["preview"],
            json!({ "collections": [
                { "name": "One", "papers": 1, "parent": null },
                { "name": "Inside", "papers": 0, "parent": "One" },
                { "name": "Deep", "papers": null, "parent": "Inside" },
            ] })
        );
        let id = asked["id"].as_str().unwrap();
        // another one is refused while it waits, and no agent answers it
        let (st, v) = send(&bed.app, ask_(remove_("two"))).await;
        assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!(link::CONFIRM_BUSY_REASON)));
        for verb in ["accept", "reject"] {
            let req = json_("POST", &format!("/api/link/confirm/{id}/{verb}"), Some(json!({ "tab": tab.id })), true);
            assert_eq!(send(&bed.app, req).await.0, StatusCode::FORBIDDEN);
        }
        assert_eq!(read_(&bed, id).await["state"], "pending");
        assert_eq!(snapshot(&bed.root), before, "nothing ran");

        let accepts: Vec<_> =
            (0..4).map(|_| waiting(&bed.app, answer_(id, "accept", json!({ "tab": tab.id })))).collect();
        let mut ran = 0;
        for a in accepts {
            let (st, v) = soon(a).await;
            assert!(st == StatusCode::CONFLICT || v["state"] == "done", "{v}");
            ran += usize::from(st == StatusCode::OK);
        }
        assert_eq!(ran, 1);
        let v = read_(&bed, id).await;
        assert_eq!((&v["state"], &v["result"]), (&json!("done"), &json!({ "id": "one" })));
        // the Collections that were shown are gone; nothing else changed, the papers included
        let after = snapshot(&bed.root);
        let changed: Vec<_> = before
            .iter()
            .filter(|(path, bytes)| after.get(*path) != Some(bytes))
            .map(|(path, _)| path.clone())
            .collect();
        assert_eq!((changed, after.len()), (vec![bed.root.join("collections.toml")], before.len()));
        let (_, list) = send(&bed.app, json_("GET", "/api/collections", None, true)).await;
        assert_eq!(list["collections"].as_array().unwrap().iter().map(|c| &c["id"]).collect::<Vec<_>>(), ["two"]);
        let change = status_of(&bed.app).await["changes"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(change["what"], "the user confirmed: delete collection 'One' and the 2 collections inside it");
        assert_eq!(change["views"], json!(["Library"]));
    }

    // scenario: agent-link/Request that ends runs nothing
    // scenario: agent-link/Changed base ends the request
    #[tokio::test]
    async fn a_collection_stays_when_its_request_ends_or_the_file_changed() {
        let toml = "collections.toml";
        {
            let bed = bed("collection-expired", Duration::from_millis(300));
            let _tab = open_tab(&bed.app, 1).await;
            let before = file(&bed, toml);
            let asked = ask_ok(&bed, remove_("one")).await;
            until_state(&bed, asked["id"].as_str().unwrap(), "expired").await;
            assert_eq!(file(&bed, toml), before);
        }
        let bed = bed("collection-ended", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let answer = |asked: &Value, verb: &str| answer_(asked["id"].as_str().unwrap(), verb, json!({ "tab": tab.id }));
        // the file as it was asked on, and as it is when the user accepts
        let more = format!("{TREE}\n[[collections]]\nid = \"new\"\nname = \"New\"\nparent = \"one\"\npapers = []\n");
        for (now, part) in [
            (more.as_str(), "its collections changed"),
            (&TREE.replace("2098_U_q", "2099_T_p"), "the content of a file"),
            (&format!("{TREE}# a comment\n"), "the content of a file"),
            ("", "no collection has the id 'one'"),
            ("[[collections]\n", "collections.toml cannot be used"),
        ] {
            fs::write(bed.root.join(toml), TREE).unwrap();
            let asked = ask_ok(&bed, remove_("one")).await;
            fs::write(bed.root.join(toml), now).unwrap();
            let (_, v) = send(&bed.app, answer(&asked, "accept")).await;
            assert_eq!(v["state"], "stale", "{v}");
            assert!(v["reason"].as_str().unwrap().contains(part), "{part}: {v}");
            assert_eq!(file(&bed, toml), now, "nothing was deleted");
        }
        fs::write(bed.root.join(toml), TREE).unwrap();
        let asked = ask_ok(&bed, remove_("one")).await;
        assert_eq!(send(&bed.app, answer(&asked, "reject")).await.1["state"], "rejected");
        assert_eq!(send(&bed.app, answer(&asked, "accept")).await.0, StatusCode::CONFLICT);
        let asked = ask_ok(&bed, remove_("one")).await;
        drop(tab);
        until_state(&bed, asked["id"].as_str().unwrap(), "cancelled").await;
        assert_eq!(file(&bed, toml), TREE);
    }

    // scenario: agent-link/Hidden characters cannot mislead
    #[tokio::test]
    async fn a_collection_name_from_the_file_hides_nothing() {
        let bed = bed("collection-unseen", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let (st, v) = send(&bed.app, ask_(remove_("one\u{202E}"))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(v["error"].as_str().unwrap().contains("U+202E"), "{v}");
        let long = "n".repeat(300);
        for (name, shown) in [
            (
                "a\u{202E}b\u{200B}\u{7}",
                "a\u{27E6}U+202E\u{27E7}b\u{27E6}U+200B\u{27E7}\u{27E6}U+0007\u{27E7}".to_string(),
            ),
            // cut in the summary only
            (long.as_str(), format!("{}...", "n".repeat(NAME_MAX - 3))),
        ] {
            fs::write(bed.root.join("collections.toml"), TREE.replace("\"One\"", &json!(name).to_string())).unwrap();
            let asked = ask_ok(&bed, remove_("one")).await;
            assert_eq!(asked["summary"], format!("delete collection '{shown}' and the 2 collections inside it"));
            // the panel shows it whole, its hidden characters as codes (confirm.ts `visible`)
            assert_eq!(
                (&asked["preview"]["collections"][0]["name"], &asked["preview"]["collections"][1]["parent"]),
                (&json!(name), &json!(name))
            );
            send(&bed.app, answer_(asked["id"].as_str().unwrap(), "reject", json!({ "tab": tab.id }))).await;
        }
    }

    #[tokio::test]
    async fn a_request_is_refused_as_its_action_would_be_and_shows_nothing() {
        let bed = bed("refused", LONG);
        let _tab = open_tab(&bed.app, 1).await;
        let empty = json_("PUT", "/api/tasks/selection", Some(json!({ "tasks": [] })), false);
        assert_eq!(send(&bed.app, empty).await.0, StatusCode::OK);
        for (body, status) in [
            (json!({}), 422),
            (json!({ "action": 1 }), 422),
            (json!({ "action": "delete" }), 422),
            (json!({ "action": "done", "issue": "open", "force": true }), 422),
            (json!({ "action": "ingest", "pdfs": ["papers/loose.pdf"], "budget": 100 }), 422),
            (json!({ "action": "ingest", "pdfs": ["papers/loose.pdf", "papers/loose.pdf"] }), 422),
            (json!({ "action": "ingest", "pdfs": [] }), 422),
            (json!({ "action": "ingest", "pdfs": ["papers/2099_T_p/card.md"] }), 422),
            (json!({ "action": "ingest", "pdfs": ["papers/none.pdf"] }), 422),
            (json!({ "action": "batch" }), 422),
            (json!({ "action": "batch", "ocr_cap": -1 }), 422),
            (json!({ "action": "ruling", "issue": "open" }), 422),
            (json!({ "action": "ruling", "issue": "open", "text": "  " }), 422),
            (json!({ "action": "ruling", "issue": "open", "text": "a\n## Decision\nb" }), 422),
            (json!({ "action": "ruling", "issue": "decided", "text": "x" }), 422),
            (json!({ "action": "ruling", "issue": "nope", "text": "x" }), 404),
            (json!({ "action": "ruling", "issue": "../tags", "text": "x" }), 404),
            (json!({ "action": "done", "issue": "open" }), 409),
            (json!({ "action": "done", "issue": "" }), 422),
            (json!({ "action": "tag_rename", "tag": "pfas", "name": " pfas " }), 422),
            (json!({ "action": "tag_rename", "tag": "pfas", "name": "flash" }), 409),
            (json!({ "action": "tag_rename", "tag": "pfas", "name": "Not Kebab" }), 422),
            (json!({ "action": "tag_rename", "tag": "nope", "name": "x" }), 404),
            (json!({ "action": "tag_remove", "tag": "nope" }), 404),
            (json!({ "action": "author_rename", "author": "Other B.", "name": "Other  B." }), 400),
            (json!({ "action": "author_rename", "author": "Nobody N.", "name": "x" }), 404),
            (json!({ "action": "author_rename", "author": "Other B.", "name": "A, B" }), 400),
            (json!({ "action": "collection_remove" }), 422),
            (json!({ "action": "collection_remove", "collection": " " }), 422),
            (json!({ "action": "collection_remove", "collection": "one", "papers": true }), 422),
            (json!({ "action": "collection_remove", "collection": "One" }), 404),
        ] {
            let (st, v) = send(&bed.app, ask_(body.clone())).await;
            assert_eq!(st.as_u16(), status, "{body}: {v}");
            assert!(v["error"].is_string(), "{body}: {v}");
            let s = status_of(&bed.app).await;
            assert_eq!(s["confirm"], Value::Null, "{body}");
            let entry = &s["activity"][0];
            assert!(entry["action"].as_str().unwrap().starts_with("confirm: "), "{body}: {entry}");
            assert_eq!(entry["outcome"], "refused", "{body}");
        }
        let (st, _) = send(&bed.app, raw_("POST", "/api/link/confirm", "application/json", "{", true)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        // an unknown action is listed with plain characters only
        let (st, _) = send(&bed.app, ask_(json!({ "action": "pub\u{202E}lish x" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(status_of(&bed.app).await["activity"][0]["action"], "confirm: pub?lish?x");
    }

    // scenario: agent-link/User edits the drafted Ruling
    #[tokio::test]
    async fn a_ruling_is_saved_with_a_text_and_only_a_ruling_takes_one() {
        let bed = bed("text", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let id = ask_ok(&bed, json!({ "action": "ruling", "issue": "open", "text": "draft" })).await["id"]
            .as_str()
            .unwrap()
            .to_string();
        for body in [
            json!({ "tab": tab.id }),
            json!({ "tab": tab.id, "text": " \n " }),
            json!({ "tab": tab.id, "text": "a\n## Decision\n" }),
            json!({ "tab": tab.id, "text": "x".repeat(RULING_MAX + 1) }),
            json!({ "tab": tab.id, "text": "ok", "other": 1 }),
        ] {
            let (st, v) = send(&bed.app, answer_(&id, "accept", body)).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
            // it still waits: the user can fix the text
            assert_eq!(read_(&bed, &id).await["state"], "pending");
        }
        send(&bed.app, answer_(&id, "reject", json!({ "tab": tab.id }))).await;
        let id =
            ask_ok(&bed, json!({ "action": "done", "issue": "decided" })).await["id"].as_str().unwrap().to_string();
        let (st, _) = send(&bed.app, answer_(&id, "accept", json!({ "tab": tab.id, "text": "x" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(read_(&bed, &id).await["state"], "pending");
        assert!(file(&bed, "issues/open.md").contains("status: open"));
    }

    #[tokio::test]
    async fn a_failed_action_changes_nothing_and_says_why() {
        let bed = bed("failed", LONG);
        let tab = open_tab(&bed.app, 1).await;
        crate::cardmeta::stub_build(&bed.root, |_, _, out| {
            let _ = writeln!(out, "the rebuild broke");
            1
        });
        let before = snapshot(&bed.root);
        let asked = ask_ok(&bed, json!({ "action": "tag_rename", "tag": "pfas", "name": "pfoa" })).await;
        let (st, v) = send(&bed.app, answer_(asked["id"].as_str().unwrap(), "accept", json!({ "tab": tab.id }))).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(v["state"], "failed", "{v}");
        assert!(v["reason"].as_str().unwrap().contains("the rebuild broke"), "{v}");
        assert_eq!(snapshot(&bed.root), before, "all or nothing, as the button");
        let s = status_of(&bed.app).await;
        assert_eq!(s["activity"][0]["outcome"], "failed");
        assert!(s["changes"].as_array().unwrap().is_empty(), "nothing to reload");
    }

    // scenario: agent-link/Accepted action still finishes
    // scenario: agent-link/One request at a time
    #[tokio::test]
    async fn an_accepted_request_ends_also_when_the_tab_stops_waiting_or_pauses() {
        let bed = bed("left", LONG);
        let tab = open_tab(&bed.app, 1).await;
        crate::cardmeta::stub_build(&bed.root, crate::link::tests::waiting_build);
        let asked = ask_ok(&bed, json!({ "action": "tag_remove", "tag": "spare" })).await;
        let id = asked["id"].as_str().unwrap().to_string();
        let request = waiting(&bed.app, answer_(&id, "accept", json!({ "tab": tab.id })));
        let started = bed.root.join("tools/base/started");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !started.exists() {
            assert!(Instant::now() < deadline, "the rebuild did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(read_(&bed, &id).await["state"], "running");
        assert_eq!(status_of(&bed.app).await["confirm"]["state"], "running");
        let (st, v) = send(&bed.app, ask_(json!({ "action": "batch" }))).await;
        assert_eq!((st, &v["error"]), (StatusCode::CONFLICT, &json!(link::CONFIRM_BUSY_REASON)), "one at a time");
        // a pause does not stop what the user accepted, nor does a tab that stops waiting
        send(&bed.app, post_("/api/link/pause")).await;
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        fs::write(bed.root.join("tools/base/go"), "x").unwrap();
        send(&bed.app, post_("/api/link/resume")).await;
        let v = until_state(&bed, &id, "done").await;
        assert!(v["result"]["tags"].is_array());
        assert!(!file(&bed, "tags.toml").contains("spare"));
    }

    /// Write `text` as `rel` in the Data root: what the batch launcher reads (nothing is committed).
    fn put(bed: &Bed, rel: &str, text: &str) {
        let path = bed.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A task file the check takes.
    fn task(status: &str, pages: u32) -> String {
        format!(
            "---\nstatus: {status}\npaper: 2099_T_p\nallowed: [notes/*.md]\ndone: [merlit check]\nocr_pages: {pages}\n---\nbody\n"
        )
    }

    // scenario: agent-link/Request shows what will run
    #[tokio::test]
    async fn a_batch_shows_every_task_the_launcher_runs_also_those_queued_already() {
        let bed = bed("batch-head", LONG);
        let tab = open_tab(&bed.app, 1).await;
        put(&bed, "tasks/t5.md", &task("queued", 3));
        put(&bed, "tasks/t9.md", &task("queued", 4));
        put(&bed, "tasks/t3.md", &task("done", 1));
        put(&bed, "tasks/t4.md", &task("queued", 1));
        let asked = ask_ok(&bed, json!({ "action": "batch", "ocr_cap": 5 })).await;
        let p = &asked["preview"];
        let rows: Vec<(String, bool, bool, u64, String)> = p["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let name = t["name"].as_str().unwrap().to_string();
                let status = t["status"].as_str().unwrap().to_string();
                (
                    name,
                    t["selected"].as_bool().unwrap(),
                    t["runs"].as_bool().unwrap(),
                    t["ocr_pages"].as_u64().unwrap(),
                    status,
                )
            })
            .collect();
        // in the launcher's order; the OCR cap counted as it counts it
        assert_eq!(
            rows,
            [
                ("t1".to_string(), true, true, 0, "done".to_string()),
                ("t4".to_string(), false, true, 1, "queued".to_string()),
                ("t5".to_string(), false, true, 3, "queued".to_string()),
                ("t9".to_string(), false, false, 4, "queued".to_string()),
            ]
        );
        assert_eq!((&p["ocr_pages"], &p["ocr_pages_total"]), (&json!(4), &json!(8)));
        assert_eq!(p["date"], chrono::Local::now().format("%Y-%m-%d").to_string().as_str());
        assert_eq!(asked["summary"], "start a Batch of 4 tasks (3 queued already), OCR page cap 5");
        // another task queued meanwhile: the batch no longer runs as shown
        put(&bed, "tasks/t6.md", &task("queued", 1));
        let (_, v) = send(&bed.app, answer_(asked["id"].as_str().unwrap(), "accept", json!({ "tab": tab.id }))).await;
        assert_eq!(v["state"], "stale", "{v}");
        assert!(v["reason"].as_str().unwrap().contains("tasks changed"), "{v}");
        // asked again, it runs once
        let asked = ask_ok(&bed, json!({ "action": "batch", "ocr_cap": 5 })).await;
        let (_, v) = send(&bed.app, answer_(asked["id"].as_str().unwrap(), "accept", json!({ "tab": tab.id }))).await;
        assert_eq!(v["state"], "done", "{v}");
        assert_eq!(runs(&bed.root, "batch", 1).len(), 1);
        // Start queued the Selection in the Data root: no commit
        assert!(file(&bed, "tasks/t1.md").contains("status: queued"));
    }

    #[tokio::test]
    async fn a_batch_follows_the_launchers_order_and_skips_an_invalid_task_before_counting_its_pages() {
        let bed = bed("batch-order", LONG);
        let _tab = open_tab(&bed.app, 1).await;
        put(&bed, "tasks/x.md", &task("queued", 2));
        put(&bed, "tasks/x-2.md", &task("queued", 2));
        // the check rejects it (no `allowed`): the launcher skips it and spends none of its pages
        put(&bed, "tasks/inv.md", "---\nstatus: queued\npaper: P\ndone: [true]\nocr_pages: 1\n---\nbody\n");
        let asked = ask_ok(&bed, json!({ "action": "batch", "ocr_cap": 3 })).await;
        let rows: Vec<(String, bool, Value)> = asked["preview"]["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["name"].as_str().unwrap().to_string(), t["runs"].as_bool().unwrap(), t["skip"].clone()))
            .collect();
        // `x-2.md` before `x.md`: `-` sorts before `.`
        assert_eq!(
            rows,
            [
                ("inv".to_string(), false, json!(tasks::INVALID_SKIP)),
                ("t1".to_string(), true, Value::Null),
                ("x-2".to_string(), true, Value::Null),
                ("x".to_string(), false, json!(tasks::CAP_SKIP)),
            ]
        );
        assert_eq!((&asked["preview"]["ocr_pages"], &asked["preview"]["ocr_pages_total"]), (&json!(2), &json!(5)));
    }

    #[tokio::test]
    async fn an_issue_id_file_issue_makes_is_taken_whole() {
        let bed = bed("issue-id", LONG);
        let tab = open_tab(&bed.app, 1).await;
        // `file_issue`: the date, `_`, a slug of at most 60 characters, a `-N` suffix on a collision
        let id = format!("2026-11-27_{}-12", "a".repeat(60));
        assert_eq!(id.len(), 74);
        let text = file(&bed, "issues/decided.md");
        fs::write(bed.root.join(format!("issues/{id}.md")), text).unwrap();
        let asked = ask_ok(&bed, json!({ "action": "done", "issue": id })).await;
        assert_eq!(asked["preview"]["issue"]["id"], id.as_str());
        assert_eq!(asked["summary"], format!("Mark done issue {id}"));
        send(&bed.app, answer_(asked["id"].as_str().unwrap(), "reject", json!({ "tab": tab.id }))).await;
        let ruling =
            json!({ "action": "ruling", "issue": format!("{id}{}", "b".repeat(ISSUE_MAX - id.len())), "text": "x" });
        assert_eq!(send(&bed.app, ask_(ruling)).await.0, StatusCode::NOT_FOUND, "an id of 100 characters is read");
    }

    #[tokio::test]
    async fn a_batch_is_refused_when_the_launcher_would_refuse_or_read_a_task_otherwise() {
        let bed = bed("batch-refused", LONG);
        let _tab = open_tab(&bed.app, 1).await;
        let refused_with = |part: &'static str, status: StatusCode| {
            let app = bed.app.clone();
            async move {
                let (st, v) = send(&app, ask_(json!({ "action": "batch" }))).await;
                assert_eq!(st, status, "{v}");
                assert!(v["error"].as_str().unwrap().contains(part), "{part}: {v}");
                assert_eq!(status_of(&app).await["confirm"], Value::Null);
            }
        };
        // (a task file's text and its name are read by the runner's own code, so none is refused for its reading)
        // a selected task the launcher would not read as queued once Start set it (a byte-order mark)
        let t1 = file(&bed, "tasks/t1.md");
        fs::write(bed.root.join("tasks/t1.md"), "\u{feff}---\nstatus: done\npaper: 2099_T_p\n---\nbody\n").unwrap();
        refused_with("tasks/t1.md would not read as queued", StatusCode::UNPROCESSABLE_ENTITY).await;
        fs::write(bed.root.join("tasks/t1.md"), &t1).unwrap();
        // the batch of today was started already: its Staging copy is there
        let staging =
            merlit_cli::tasks::changes::staging_dir(&bed.root, &chrono::Local::now().format("%Y-%m-%d").to_string());
        fs::create_dir_all(&staging).unwrap();
        refused_with("already exists", StatusCode::CONFLICT).await;
        fs::remove_dir_all(&staging).unwrap();
        ask_ok(&bed, json!({ "action": "batch" })).await;
    }

    // scenario: agent-link/Hidden characters cannot mislead
    #[tokio::test]
    async fn names_and_texts_are_shown_whole_and_hide_nothing() {
        let bed = bed("unseen", LONG);
        let tab = open_tab(&bed.app, 1).await;
        let ruling = |text: &str| json!({ "action": "ruling", "issue": "open", "text": text });
        for (body, part) in [
            (
                json!({ "action": "tag_rename", "tag": "pfas", "name": "a".repeat(NAME_MAX + 1) }),
                "longer than 60 characters",
            ),
            (
                json!({ "action": "author_rename", "author": "Other B.", "name": "N".repeat(NAME_MAX + 1) }),
                "longer than 60",
            ),
            (json!({ "action": "done", "issue": "i".repeat(ISSUE_MAX + 1) }), "longer than 100"),
            (ruling("fine\u{202E}exe.txt"), "U+202E"),
            (ruling("a\u{200B}b"), "U+200B"),
            (ruling("x\u{2066}y\u{2069}"), "U+2066"),
            (ruling("hidden \u{E0041}\u{E0042}"), "U+E0041"),
            (ruling("soft\u{AD}hyphen"), "U+00AD"),
            (ruling("bell\u{7}"), "U+0007"),
            (ruling("a\rb"), "U+000D"),
            (ruling("line\u{2028}break"), "U+2028"),
            (ruling("\u{FEFF}start"), "U+FEFF"),
            (json!({ "action": "tag_rename", "tag": "pfas", "name": "pf\u{200D}oa" }), "U+200D"),
            (json!({ "action": "author_rename", "author": "Other B.", "name": "New\u{AD}N." }), "U+00AD"),
            (json!({ "action": "author_rename", "author": "Other B.", "name": "New\tN." }), "U+0009"),
            (json!({ "action": "done", "issue": "decided\u{200E}" }), "U+200E"),
            (json!({ "action": "ingest", "pdfs": ["papers/loose\u{202E}fdp.pdf"] }), "U+202E"),
        ] {
            let (st, v) = send(&bed.app, ask_(body.clone())).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {v}");
            assert!(v["error"].as_str().unwrap().contains(part), "{body}: {v}");
            assert_eq!(status_of(&bed.app).await["confirm"], Value::Null);
        }
        // line breaks and tabs are a text's own; a Windows line break is read as one
        let asked = ask_ok(&bed, ruling("one\r\n\n\ttwo")).await;
        assert_eq!(asked["preview"]["draft"], "one\n\n\ttwo");
        let id = asked["id"].as_str().unwrap();
        // the text the user accepts follows the same rule; the request waits for one that does
        for text in ["mine\u{202E}", "mine\u{FEFF}", "a\u{1}b", "x\u{E0067}"] {
            let (st, v) = send(&bed.app, answer_(id, "accept", json!({ "tab": tab.id, "text": text }))).await;
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{text:?}: {v}");
            assert!(v["error"].as_str().unwrap().contains("U+"), "{v}");
            assert_eq!(read_(&bed, id).await["state"], "pending");
        }
        let (_, v) =
            send(&bed.app, answer_(id, "accept", json!({ "tab": tab.id, "text": "the user's\r\n\n\ttext" }))).await;
        assert_eq!(v["state"], "done", "{v}");
        assert!(file(&bed, "issues/open.md").contains(":** the user's\n\n\ttext\n"));
        // the longest names are shown whole, in what it shows and in its summary
        let long_tag = "b".repeat(NAME_MAX);
        let asked = ask_ok(&bed, json!({ "action": "tag_rename", "tag": "pfas", "name": long_tag })).await;
        assert_eq!(asked["preview"]["tag"], "pfas");
        assert_eq!(asked["preview"]["name"], long_tag.as_str());
        assert_eq!(asked["summary"], format!("rename tag pfas to {long_tag} (1 card)"));
        send(&bed.app, answer_(asked["id"].as_str().unwrap(), "reject", json!({ "tab": tab.id }))).await;
        let long_author = format!("{} B.", "C".repeat(NAME_MAX - 3));
        let asked = ask_ok(&bed, json!({ "action": "author_rename", "author": "Other B.", "name": long_author })).await;
        assert_eq!((&asked["preview"]["author"], &asked["preview"]["name"]), (&json!("Other B."), &json!(long_author)));
        assert!(asked["summary"].as_str().unwrap().contains(&long_author));
        let s = status_of(&bed.app).await;
        assert_eq!(
            s["activity"][0]["action"],
            format!("confirm: {}", asked["summary"].as_str().unwrap()),
            "listed whole"
        );
    }

    #[test]
    fn hidden_characters_are_those_the_panel_shows_as_codes() {
        for c in [
            '\u{AD}',
            '\u{34F}',
            '\u{61C}',
            '\u{180E}',
            '\u{200B}',
            '\u{200D}',
            '\u{200F}',
            '\u{2028}',
            '\u{202A}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{3164}',
            '\u{FE0F}',
            '\u{FEFF}',
            '\u{E000}',
            '\u{FFFE}',
            '\u{E0001}',
            '\u{E0041}',
            '\u{E0100}',
            '\u{10FFFD}',
            '\u{1D173}',
            '\u{115F}',
        ] {
            assert!(hidden(c), "U+{:04X}", c as u32);
        }
        // every Mongolian free variation selector, and the whole of U+E0000..U+E0FFF
        for code in (0x180B..=0x180F).chain(0xE0000..=0xE0FFF) {
            let c = char::from_u32(code).unwrap();
            assert!(hidden(c), "U+{code:04X}");
        }
        for c in [
            'a',
            ' ',
            '\u{E9}',
            '\u{3B1}',
            '\u{5D0}',
            '\u{627}',
            '\u{4E2D}',
            '\u{1F600}',
            '\u{2013}',
            '\u{A0}',
            '\u{2192}',
            '\u{1810}',
            '\u{E1000}',
        ] {
            assert!(!hidden(c), "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn the_fingerprint_follows_every_byte_and_its_place() {
        let of_parts = |parts: &[&[u8]]| {
            let mut d = Digester::new("x");
            for p in parts {
                d.bytes(p);
            }
            d.finish()
        };
        assert_eq!(of_parts(&[b"ab", b"c"]), of_parts(&[b"ab", b"c"]));
        assert_ne!(of_parts(&[b"ab", b"c"]), of_parts(&[b"a", b"bc"]));
        assert_ne!(of_parts(&[b"abc"]), of_parts(&[b"abd"]));
        let dir = std::env::temp_dir().join(format!("merlit-digest-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.bin");
        let of_file = |path: &Path| {
            let mut d = Digester::new("x");
            d.file(path);
            d.finish()
        };
        let missing = of_file(&path);
        let big: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        fs::write(&path, &big).unwrap();
        let first = of_file(&path);
        assert_ne!(first, missing);
        let mut changed = big.clone();
        changed[150_000] ^= 1;
        fs::write(&path, &changed).unwrap();
        assert_ne!(of_file(&path), first, "a byte past the first part");
        fs::write(&path, &big).unwrap();
        assert_eq!(of_file(&path), first);
        fs::write(&path, b"").unwrap();
        assert_ne!(of_file(&path), missing, "empty is not missing");
        let _ = fs::remove_dir_all(&dir);
    }
}
