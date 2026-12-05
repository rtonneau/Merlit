//! Publish: commit every uncommitted change to the base content and push it to `origin/main`.
//!
//! The scope is [`SCOPE`]: paper folders, issues, tasks, synthesis pages, notes, the generated
//! files and the two TOML lists. Code, `env/` and lockfiles are never committed here, and files
//! the user staged outside the scope stay staged and uncommitted (`git commit -- <paths>`). The
//! pre-commit hook runs as for any commit: when it fails nothing is committed and the paths this
//! module staged are unstaged again. After the commit, `git pull --rebase --autostash origin
//! main` takes in what the remote has, then `git push origin main`. A rebase conflict is aborted
//! (the local commit is kept); a failed push keeps the commit, and the next Publish only pushes.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde::Serialize;

use literarthur_core::frontmatter::{self, Value};

/// The paths Publish commits: directories end with `/`.
pub const SCOPE: &[&str] = &[
    "papers/",
    "issues/",
    "synthesis/",
    "notes/",
    "tasks/",
    "INDEX.md",
    "library.bib",
    "records.sql",
    "records.sqlite",
    "tags.toml",
    "authors.toml",
];

/// The only branch Publish commits on and pushes.
pub const BRANCH: &str = "main";

#[derive(Debug, Serialize, PartialEq)]
pub struct Pending {
    /// The checked-out branch ("HEAD" when detached).
    pub branch: String,
    /// Changed or untracked files in the scope.
    pub files: usize,
    /// Local commits `origin/main` does not have.
    pub ahead: usize,
}

#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Serialize, PartialEq)]
pub struct Published {
    /// Short hash of the new commit; None when there was nothing to commit and only a push.
    pub commit: Option<String>,
    /// The commit subject; None with no new commit.
    pub subject: Option<String>,
    /// Commits pushed.
    pub pushed: usize,
}

#[derive(Debug, PartialEq)]
pub enum PublishError {
    /// Nothing to publish, or the request cannot be honoured: 422.
    Invalid(String),
    /// Git refused (wrong branch, hook, conflict, push): 409.
    Conflict(String),
}

fn git(root: &Path, args: &[&str]) -> Result<Output, PublishError> {
    Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| PublishError::Conflict(format!("cannot run git: {e}")))
}

fn text(out: &Output) -> String {
    let mut s = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let o = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !o.is_empty() {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(&o);
    }
    s
}

fn ok(root: &Path, args: &[&str], what: &str) -> Result<String, PublishError> {
    let out = git(root, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(PublishError::Conflict(format!("{what}: {}", text(&out))))
    }
}

/// One changed file in the scope: git's two status letters and its path.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub index: char,
    pub worktree: char,
    pub path: String,
}

impl Change {
    pub fn is_new(&self) -> bool {
        self.index == '?' || self.index == 'A'
    }
    pub fn is_deleted(&self) -> bool {
        self.index == 'D' || self.worktree == 'D'
    }
}

/// The scope's changed files (`git status --porcelain -z`, untracked files listed one by one).
pub fn changes(root: &Path) -> Result<Vec<Change>, PublishError> {
    let mut args = vec!["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames", "--"];
    args.extend(SCOPE.iter().map(|s| s.trim_end_matches('/')));
    let out = git(root, &args)?;
    if !out.status.success() {
        return Err(PublishError::Conflict(format!("git status failed: {}", text(&out))));
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    Ok(raw
        .split('\0')
        .filter(|e| e.len() > 3)
        .map(|e| {
            let mut c = e.chars();
            let index = c.next().unwrap_or(' ');
            let worktree = c.next().unwrap_or(' ');
            Change { index, worktree, path: e[3..].to_string() }
        })
        .collect())
}

pub fn branch(root: &Path) -> Result<String, PublishError> {
    ok(root, &["rev-parse", "--abbrev-ref", "HEAD"], "cannot read the branch")
}

/// The commit HEAD names; empty when there is none yet.
pub fn head(root: &Path) -> String {
    git(root, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Commits of HEAD that `origin/main` lacks (0 when there is no `origin/main` yet).
pub fn ahead(root: &Path) -> usize {
    git(root, &["rev-list", "--count", "origin/main..HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(0)
}

pub fn pending(root: &Path) -> Result<Pending, PublishError> {
    Ok(Pending { branch: branch(root)?, files: changes(root)?.len(), ahead: ahead(root) })
}

/// What a card says about its paper: key and title.
pub type CardInfo = Option<(String, String)>;

/// Key and title of `papers/<folder>/card.md`, read from the working tree.
pub fn card_info(root: &Path, folder: &str) -> CardInfo {
    let doc = std::fs::read_to_string(root.join("papers").join(folder).join("card.md")).ok()?;
    let (fm, _) = frontmatter::parse(&doc);
    let get = |k: &str| match fm.get(k) {
        Some(Value::Text(t)) if !t.is_empty() => Some(t.clone()),
        _ => None,
    };
    Some((get("key")?, get("title").unwrap_or_default()))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".md").unwrap_or(name).to_string()
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if !v.contains(&s) {
        v.push(s);
    }
}

/// The commit message for `changes`: a subject naming what was added (or counting the kinds of
/// change), then a body listing each kind. `card` gives a paper folder's key and title.
pub fn message(changes: &[Change], card: impl Fn(&str) -> CardInfo) -> String {
    let mut added: Vec<(String, String)> = vec![];
    let mut removed: Vec<String> = vec![];
    let mut edited: Vec<String> = vec![];
    let mut updated: Vec<String> = vec![];
    let (mut issues, mut tasks, mut synthesis, mut notes) = (vec![], vec![], vec![], vec![]);
    let (mut tags, mut authors, mut generated) = (false, false, vec![]);
    // Folders whose card is new or deleted: their other files are part of that.
    let mut whole: Vec<String> = vec![];
    for c in changes {
        if let Some(folder) = c.path.strip_prefix("papers/").and_then(|r| r.strip_suffix("/card.md")) {
            if !folder.contains('/') && (c.is_new() || c.is_deleted()) {
                whole.push(folder.to_string());
            }
        }
    }
    for c in changes {
        let p = c.path.as_str();
        if let Some(rest) = p.strip_prefix("papers/") {
            let Some((folder, file)) = rest.split_once('/') else { continue };
            let label = || card(folder).map(|(k, _)| k).unwrap_or_else(|| folder.to_string());
            if file == "card.md" && c.is_new() {
                let (k, t) = card(folder).unwrap_or_else(|| (folder.to_string(), String::new()));
                added.push((k, t));
            } else if file == "card.md" && c.is_deleted() {
                removed.push(folder.to_string());
            } else if whole.iter().any(|w| w == folder) {
            } else if file == "card.md" {
                push_unique(&mut edited, label());
            } else {
                push_unique(&mut updated, label());
            }
        } else if p.starts_with("issues/") {
            push_unique(&mut issues, stem(p));
        } else if p.starts_with("tasks/") {
            push_unique(&mut tasks, stem(p));
        } else if p.starts_with("synthesis/") {
            push_unique(&mut synthesis, stem(p));
        } else if p.starts_with("notes/") {
            push_unique(&mut notes, stem(p));
        } else if p == "tags.toml" {
            tags = true;
        } else if p == "authors.toml" {
            authors = true;
        } else {
            push_unique(&mut generated, p.to_string());
        }
    }
    added.sort();
    let edited: Vec<String> = edited.into_iter().filter(|e| !added.iter().any(|(k, _)| k == e)).collect();
    let subject = if !added.is_empty() {
        let keys: Vec<&str> = added.iter().map(|(k, _)| k.as_str()).collect();
        let shown = if keys.len() > 4 { format!("{}, …", keys[..4].join(", ")) } else { keys.join(", ") };
        format!("ingest: {} ({shown})", plural(added.len(), "paper", "papers"))
    } else {
        let mut parts = vec![];
        let mut count = |n: usize, one: &str, many: &str| {
            if n > 0 {
                parts.push(plural(n, one, many));
            }
        };
        count(edited.len(), "card edited", "cards edited");
        count(updated.len(), "paper updated", "papers updated");
        count(removed.len(), "paper removed", "papers removed");
        count(issues.len(), "issue", "issues");
        count(tasks.len(), "task", "tasks");
        count(synthesis.len(), "synthesis page", "synthesis pages");
        count(notes.len(), "note", "notes");
        if tags {
            parts.push("tags".into());
        }
        if authors {
            parts.push("authors".into());
        }
        if parts.is_empty() {
            parts.push("generated files rebuilt".into());
        }
        format!("base: {}", parts.join(", "))
    };
    let mut body: Vec<String> = vec![];
    if !added.is_empty() {
        body.push("Added:".into());
        for (k, t) in &added {
            body.push(if t.is_empty() { format!("- {k}") } else { format!("- {k}: {t}") });
        }
    }
    let mut line = |label: &str, v: &[String]| {
        if !v.is_empty() {
            body.push(format!("{label}: {}", v.join(", ")));
        }
    };
    line("Removed", &removed);
    line("Cards edited", &edited);
    line("Papers updated", &updated);
    line("Issues", &issues);
    line("Tasks", &tasks);
    line("Synthesis", &synthesis);
    line("Notes", &notes);
    if tags {
        body.push("Tags: tags.toml".into());
    }
    if authors {
        body.push("Authors: authors.toml".into());
    }
    if body.is_empty() {
        subject
    } else {
        format!("{subject}\n\n{}\n", body.join("\n"))
    }
}

/// The refusal when there is nothing to commit and nothing to push.
pub const NOTHING: &str = "nothing to publish";

/// The checked-out branch, refused unless it is `BRANCH`.
pub fn on_branch(root: &Path) -> Result<String, PublishError> {
    let b = branch(root)?;
    if b != BRANCH {
        return Err(PublishError::Conflict(format!("Publish works on {BRANCH} only; the checkout is on {b}")));
    }
    Ok(b)
}

/// Commit the scope's changes on `main` (when there are any), take in `origin/main` and push.
pub fn publish(root: &Path) -> Result<Published, PublishError> {
    on_branch(root)?;
    let list = changes(root)?;
    let mut commit = None;
    let mut subject = None;
    if !list.is_empty() {
        let msg = message(&list, |f| card_info(root, f));
        let paths: Vec<&str> = list.iter().map(|c| c.path.as_str()).collect();
        // Paths staged before: left staged if the commit fails.
        let fresh: Vec<&str> =
            list.iter().filter(|c| c.index == ' ' || c.index == '?').map(|c| c.path.as_str()).collect();
        let mut add = vec!["add", "-A", "--"];
        add.extend(&paths);
        ok(root, &add, "git add failed")?;
        let mut args = vec!["commit", "-q", "-m", msg.as_str(), "--"];
        args.extend(&paths);
        let out = git(root, &args)?;
        if !out.status.success() {
            if !fresh.is_empty() {
                let mut reset = vec!["reset", "-q", "--"];
                reset.extend(&fresh);
                let _ = git(root, &reset);
            }
            return Err(PublishError::Conflict(format!("the commit was refused, nothing was committed:\n{}", text(&out))));
        }
        commit = Some(ok(root, &["rev-parse", "--short", "HEAD"], "cannot read the commit")?);
        subject = msg.lines().next().map(str::to_string);
    } else if ahead(root) == 0 {
        return Err(PublishError::Invalid(NOTHING.into()));
    }
    let kept = |c: &Option<String>| match c {
        Some(h) => format!("Committed {h} locally; "),
        None => String::new(),
    };
    let pull = git(root, &["pull", "-q", "--rebase", "--autostash", "origin", BRANCH])?;
    if !pull.status.success() {
        let _ = git(root, &["rebase", "--abort"]);
        return Err(PublishError::Conflict(format!(
            "{}git pull --rebase failed and was undone, nothing was pushed:\n{}",
            kept(&commit),
            text(&pull)
        )));
    }
    let n = ahead(root);
    let push = git(root, &["push", "-q", "origin", BRANCH])?;
    if !push.status.success() {
        return Err(PublishError::Conflict(format!("{}the push failed:\n{}", kept(&commit), text(&push))));
    }
    // A fresh remote has no origin/main before the first push: count the commit then.
    Ok(Published { commit: commit.clone(), subject, pushed: if n == 0 && commit.is_some() { 1 } else { n } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn ch(x: &str, path: &str) -> Change {
        let mut c = x.chars();
        Change { index: c.next().unwrap(), worktree: c.next().unwrap(), path: path.into() }
    }

    fn cards(folder: &str) -> CardInfo {
        match folder {
            "2024_Smith_flash" => Some(("Smith_2024".into(), "FLASH sparing in mice".into())),
            "2025_Lee_pfoa" => Some(("Lee_2025".into(), "PFOA defluorination".into())),
            "2023_Velten_dna" => Some(("Velten_2023".into(), "Geant4-DNA".into())),
            _ => None,
        }
    }

    #[test]
    fn message_names_added_papers_then_the_other_kinds() {
        let m = message(
            &[
                ch("??", "papers/2025_Lee_pfoa/card.md"),
                ch("??", "papers/2025_Lee_pfoa/2025_Lee_pfoa.lite.md"),
                ch("??", "papers/2024_Smith_flash/card.md"),
                ch(" M", "papers/2023_Velten_dna/card.md"),
                ch(" M", "INDEX.md"),
                ch(" M", "library.bib"),
                ch("??", "issues/2026-11-26_champion-topic.md"),
            ],
            cards,
        );
        assert_eq!(
            m,
            "ingest: 2 papers (Lee_2025, Smith_2024)\n\nAdded:\n- Lee_2025: PFOA defluorination\n\
             - Smith_2024: FLASH sparing in mice\nCards edited: Velten_2023\nIssues: 2026-11-26_champion-topic\n"
        );
    }

    #[test]
    fn message_without_new_papers_counts_the_kinds() {
        let m = message(
            &[
                ch(" M", "papers/2023_Velten_dna/card.md"),
                ch(" M", "papers/2023_Velten_dna/records.yaml"),
                ch("??", "papers/2023_Velten_dna/corrections.yaml"),
                ch(" M", "tags.toml"),
                ch(" M", "issues/a.md"),
                ch(" M", "issues/b.md"),
                ch(" M", "records.sql"),
            ],
            cards,
        );
        assert_eq!(
            m,
            "base: 1 card edited, 1 paper updated, 2 issues, tags\n\nCards edited: Velten_2023\n\
             Papers updated: Velten_2023\nIssues: a, b\nTags: tags.toml\n"
        );
        assert_eq!(message(&[ch(" M", "INDEX.md")], cards), "base: generated files rebuilt");
        let many: Vec<Change> =
            (1..=6).map(|i| ch("??", &format!("papers/200{i}_A_x/card.md"))).collect();
        assert!(message(&many, |_| None).starts_with("ingest: 6 papers (2001_A_x, 2002_A_x, 2003_A_x, 2004_A_x, …)\n"));
    }

    // ---- against a real repository -------------------------------------------------------

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("literarthur-publish-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(root: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(root).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn configure(root: &Path, hooks: &Path) {
        for (k, v) in [
            ("user.name", "T"),
            ("user.email", "t@example.org"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
            ("core.hooksPath", hooks.to_str().unwrap()),
        ] {
            run(root, &["config", k, v]);
        }
    }

    /// A bare `origin` and a clone `work` on main with one committed card; hooks from `hooks/`.
    fn repo(name: &str) -> (PathBuf, PathBuf) {
        let base = tmp(name);
        let origin = base.join("origin.git");
        let work = base.join("work");
        let hooks = base.join("hooks");
        fs::create_dir_all(&hooks).unwrap();
        run(&base, &["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()]);
        run(&base, &["init", "-q", "-b", "main", work.to_str().unwrap()]);
        configure(&work, &hooks);
        fs::create_dir_all(work.join("papers/2023_Velten_dna")).unwrap();
        fs::write(work.join("papers/2023_Velten_dna/card.md"), "---\nkey: Velten_2023\ntitle: \"Old\"\n---\n").unwrap();
        fs::write(work.join("INDEX.md"), "index\n").unwrap();
        fs::write(work.join("code.rs"), "fn main() {}\n").unwrap();
        run(&work, &["add", "-A"]);
        run(&work, &["commit", "-q", "-m", "init"]);
        run(&work, &["remote", "add", "origin", origin.to_str().unwrap()]);
        run(&work, &["push", "-q", "-u", "origin", "main"]);
        (base, work)
    }

    fn add_paper(work: &Path) {
        let d = work.join("papers/2024_Smith_flash");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("card.md"), "---\nkey: Smith_2024\ntitle: \"FLASH sparing in mice\"\n---\n").unwrap();
        fs::write(d.join("2024_Smith_flash.lite.md"), "<!-- page 1 -->\ntext\n").unwrap();
        fs::write(work.join("INDEX.md"), "index 2\n").unwrap();
    }

    #[test]
    fn publish_commits_the_scope_only_and_pushes() {
        let (base, work) = repo("scope");
        add_paper(&work);
        fs::write(work.join("code.rs"), "fn main() { changed() }\n").unwrap();
        fs::write(work.join("staged.txt"), "mine\n").unwrap();
        run(&work, &["add", "staged.txt"]);
        assert_eq!(pending(&work).unwrap(), Pending { branch: "main".into(), files: 3, ahead: 0 });

        let p = publish(&work).unwrap();
        assert_eq!(p.subject.as_deref(), Some("ingest: 1 paper (Smith_2024)"));
        assert_eq!(p.pushed, 1);
        let origin = base.join("origin.git");
        let files = run(&origin, &["show", "--name-only", "--format=%B", "main"]);
        assert!(files.contains("- Smith_2024: FLASH sparing in mice"), "{files}");
        assert!(files.contains("papers/2024_Smith_flash/card.md") && files.contains("INDEX.md"));
        assert!(!files.contains("code.rs") && !files.contains("staged.txt"), "{files}");
        // what was outside the scope is still there, the staged file still staged
        let st = run(&work, &["status", "--porcelain"]);
        assert!(st.contains("M code.rs") && st.contains("A  staged.txt"), "{st}");
        assert_eq!(pending(&work).unwrap(), Pending { branch: "main".into(), files: 0, ahead: 0 });
        assert_eq!(publish(&work), Err(PublishError::Invalid("nothing to publish".into())));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_failing_hook_commits_nothing_and_unstages() {
        let (base, work) = repo("hook");
        fs::write(base.join("hooks/pre-commit"), "#!/bin/sh\necho 'check.py: 1 error' >&2\nexit 1\n").unwrap();
        add_paper(&work);
        let head = run(&work, &["rev-parse", "HEAD"]);
        let Err(PublishError::Conflict(m)) = publish(&work) else { panic!("expected a refusal") };
        assert!(m.contains("check.py: 1 error"), "{m}");
        assert_eq!(run(&work, &["rev-parse", "HEAD"]), head);
        let st = run(&work, &["status", "--porcelain"]);
        assert!(!st.lines().any(|l| l.starts_with('A')), "{st}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_failed_push_keeps_the_commit_and_the_next_publish_pushes_it() {
        let (base, work) = repo("push");
        add_paper(&work);
        let origin = base.join("origin.git");
        let moved = base.join("gone.git");
        fs::rename(&origin, &moved).unwrap();
        let Err(PublishError::Conflict(m)) = publish(&work) else { panic!("expected a failure") };
        assert!(m.starts_with("Committed ") && m.contains("failed"), "{m}");
        assert_eq!(pending(&work).unwrap().files, 0);
        assert_eq!(pending(&work).unwrap().ahead, 1);
        fs::rename(&moved, &origin).unwrap();
        let p = publish(&work).unwrap();
        assert_eq!((p.commit, p.pushed), (None, 1));
        assert_eq!(pending(&work).unwrap().ahead, 0);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn behind_origin_rebases_then_pushes_and_a_conflict_is_undone() {
        let (base, work) = repo("behind");
        // another clone pushes a change first
        let other = base.join("other");
        run(&base, &["clone", "-q", "-c", "core.autocrlf=false", base.join("origin.git").to_str().unwrap(), other.to_str().unwrap()]);
        configure(&other, &base.join("hooks"));
        fs::write(other.join("tags.toml"), "[tags]\nflash = \"\"\n").unwrap();
        run(&other, &["add", "-A"]);
        run(&other, &["commit", "-q", "-m", "tags"]);
        run(&other, &["push", "-q"]);

        add_paper(&work);
        fs::write(work.join("code.rs"), "dirty, kept by autostash\n").unwrap();
        let p = publish(&work).unwrap();
        assert_eq!(p.pushed, 1);
        assert!(work.join("tags.toml").is_file());
        assert_eq!(fs::read_to_string(work.join("code.rs")).unwrap(), "dirty, kept by autostash\n");

        // now both edit INDEX.md: the rebase conflicts
        run(&other, &["pull", "-q"]);
        fs::write(other.join("INDEX.md"), "theirs\n").unwrap();
        run(&other, &["commit", "-q", "-am", "theirs"]);
        run(&other, &["push", "-q"]);
        fs::write(work.join("INDEX.md"), "ours\n").unwrap();
        let Err(PublishError::Conflict(m)) = publish(&work) else { panic!("expected a conflict") };
        assert!(m.contains("undone"), "{m}");
        assert_eq!(fs::read_to_string(work.join("INDEX.md")).unwrap(), "ours\n");
        assert!(!work.join(".git/rebase-merge").exists() && !work.join(".git/rebase-apply").exists());
        assert_eq!(pending(&work).unwrap().files, 0); // committed locally
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn publish_refuses_another_branch() {
        let (base, work) = repo("branch");
        run(&work, &["switch", "-q", "-c", "feat/x"]);
        add_paper(&work);
        assert!(matches!(publish(&work), Err(PublishError::Conflict(m)) if m.contains("main only")));
        assert_eq!(pending(&work).unwrap().branch, "feat/x");
        let _ = fs::remove_dir_all(&base);
    }
}
