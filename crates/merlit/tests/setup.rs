//! `merlit setup`: the library folder (spec `library-setup`). The folder window is never opened here:
//! every interactive run passes the hidden `--typed`, which asks on standard input (the same path as
//! a machine with no desktop), and the window itself is checked by hand.
//!
//! Every run points the User config and the state dir at a temp folder, never at the real ones. The
//! chosen folders carry spaces and accents, as the real Data root does.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use merlit_cli::data::MARKER;

/// Where a test works: `cfg` (the User config), `state`, and the folders it chooses under `lib/`.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Sandbox {
        let dir = std::env::temp_dir().join(format!("merlit-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox(dir)
    }

    /// A folder to choose: a name with spaces and accents; not created.
    fn folder(&self, name: &str) -> PathBuf {
        self.0.join("Université de Namur - Données").join(name)
    }

    /// The folder of the app icon: never the real Start menu or `~/Applications`.
    fn icons(&self) -> PathBuf {
        self.0.join("icons")
    }

    fn config_file(&self) -> PathBuf {
        self.0.join("cfg").join("config.toml")
    }

    /// `data_root` of the User config, None when there is no such setting.
    fn saved(&self) -> Option<PathBuf> {
        let text = std::fs::read_to_string(self.config_file()).ok()?;
        let table: toml::Table = text.parse().unwrap();
        table.get("data_root").and_then(|v| v.as_str()).map(PathBuf::from)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_merlit"));
        c.args(args)
            .current_dir(&self.0)
            .env("MERLIT_CONFIG_DIR", self.0.join("cfg"))
            .env("MERLIT_STATE_DIR", self.0.join("state"))
            .env("MERLIT_ICON_DIR", self.icons())
            .env_remove("MERLIT_DATA");
        c
    }

    /// `merlit setup <args>` with `input` on standard input; no window can open.
    fn setup(&self, args: &[&str], input: &str) -> Output {
        self.setup_env(args, input, &[])
    }

    fn setup_env(&self, args: &[&str], input: &str, env: &[(&str, &Path)]) -> Output {
        let mut c = self.command(&[&["setup", "--typed"], args].concat());
        for (k, v) in env {
            c.env(k, v);
        }
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    /// `merlit setup --data <folder>`: no question, no standard input.
    fn setup_given(&self, folder: &Path) -> Output {
        self.command(&["setup", "--data", folder.to_str().unwrap()]).stdin(Stdio::null()).output().unwrap()
    }

    /// A Data root made by `data init`, whose own setting of the User config is then removed.
    fn library(&self, name: &str) -> PathBuf {
        let root = self.folder(name);
        let out = self.command(&["data", "init", root.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        std::fs::remove_file(self.config_file()).unwrap();
        root
    }

    /// A folder with a file of someone else in it.
    fn other_files(&self, name: &str) -> PathBuf {
        let dir = self.folder(name);
        std::fs::create_dir_all(dir.join("Vacances")).unwrap();
        std::fs::write(dir.join("notes.txt"), "à moi\n").unwrap();
        std::fs::write(dir.join("Vacances").join("plan.md"), "# Plan\n").unwrap();
        dir
    }

    fn set_config(&self, root: &Path) {
        std::fs::create_dir_all(self.0.join("cfg")).unwrap();
        std::fs::write(self.config_file(), format!("data_root = '{}'\n", root.display())).unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn stdout(out: &Output) -> String {
    text(&out.stdout)
}

/// Every file below `dir` (relative path, with `/`) with its bytes; folders show as their files.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = format!("{rel}{}", e.file_name().to_string_lossy());
            if e.file_type().unwrap().is_dir() {
                out.insert(format!("{name}/"), Vec::new());
                walk(&e.path(), &format!("{name}/"), out);
            } else {
                out.insert(name, std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

fn is_data_root(dir: &Path) -> bool {
    dir.join(MARKER).is_file() && dir.join("papers").is_dir() && dir.join("INDEX.md").is_file()
}

fn line(path: &Path) -> String {
    format!("{}\n", path.display())
}

// scenario: library-setup/First run asks for the folder
#[test]
fn first_run_asks_for_the_folder() {
    let sb = Sandbox::new("first");
    let dir = sb.folder("new");
    let out = sb.setup(&[], &line(&dir));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = stdout(&out);
    assert!(shown.contains("Library folder (end of input cancels): "), "{shown}");
    assert!(!shown.contains("Library folder ["), "no folder was set, so none is filled in: {shown}");
    assert_eq!(sb.saved(), Some(dir));
}

// scenario: library-setup/Current folder is filled in
#[test]
fn current_folder_is_filled_in() {
    let sb = Sandbox::new("current");
    let root = sb.library("current");
    sb.set_config(&root);
    // Enter alone keeps the folder shown
    let out = sb.setup(&[], "\n");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout(&out).contains(&format!("Library folder [{}]", root.display())), "{}", stdout(&out));
    assert_eq!(sb.saved(), Some(root.clone()));
    // another folder can be typed over it
    let other = sb.folder("other");
    let out = sb.setup(&[], &line(&other));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(sb.saved(), Some(other));
    assert!(is_data_root(&root));
}

// scenario: library-setup/Missing folder becomes a library
#[test]
fn missing_folder_becomes_a_library() {
    let sb = Sandbox::new("missing");
    let dir = sb.folder("deeper/still/new");
    assert!(!dir.exists());
    let out = sb.setup(&[], &line(&dir));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(is_data_root(&dir));
    assert_eq!(sb.saved(), Some(dir));
}

// scenario: library-setup/Empty folder becomes a library
#[test]
fn empty_folder_becomes_a_library() {
    let sb = Sandbox::new("empty");
    let dir = sb.folder("empty");
    std::fs::create_dir_all(&dir).unwrap();
    let out = sb.setup(&[], &line(&dir));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(is_data_root(&dir));
    assert_eq!(sb.saved(), Some(dir));
}

// scenario: library-setup/Existing library is chosen
#[test]
fn existing_library_is_chosen_unchanged() {
    let sb = Sandbox::new("existing");
    let root = sb.library("kept");
    std::fs::write(root.join("papers").join("mine.txt"), "a paper of mine\n").unwrap();
    // an older template text: setup must not refresh it, only `data update` does
    std::fs::write(root.join("AGENTS.md"), "my own rules\n").unwrap();
    let before = snapshot(&root);
    let out = sb.setup(&[], &line(&root));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(sb.saved(), Some(root.clone()));
    assert_eq!(snapshot(&root), before);
}

// scenario: library-setup/Subfolder is accepted
#[test]
fn subfolder_is_accepted() {
    let sb = Sandbox::new("accepted");
    let dir = sb.other_files("busy");
    let before = snapshot(&dir);
    let out = sb.setup(&[], &format!("{}y\n", line(&dir)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let sub = dir.join("Merlit-data");
    assert!(is_data_root(&sub));
    assert_eq!(sb.saved(), Some(sub.clone()));
    let mut after = snapshot(&dir);
    after.retain(|k, _| !k.starts_with("Merlit-data"));
    assert_eq!(after, before, "the other files are unchanged");
}

// scenario: library-setup/Subfolder is declined
#[test]
fn subfolder_is_declined() {
    let sb = Sandbox::new("declined");
    let dir = sb.other_files("busy");
    let before = snapshot(&dir);
    // declined, then the end of input cancels the second ask
    let out = sb.setup(&[], &format!("{}n\n", line(&dir)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = stdout(&out);
    assert_eq!(shown.matches("Library folder").count(), 2, "asks for the folder again: {shown}");
    assert!(shown.contains("Nothing changed."), "{shown}");
    assert_eq!(snapshot(&dir), before);
    assert_eq!(sb.saved(), None);
    // and the folder asked for again can be another one
    let other = sb.folder("other");
    let out = sb.setup(&[], &format!("{}n\n{}", line(&dir), line(&other)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(sb.saved(), Some(other));
    assert_eq!(snapshot(&dir), before);
}

// scenario: library-setup/Cancelled with no library set
#[test]
fn cancelled_with_no_library_set() {
    let sb = Sandbox::new("cancel-none");
    // the end of input is a cancel
    let out = sb.setup(&[], "");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout(&out).contains("`merlit setup`"), "tells the command that sets the folder later: {}", stdout(&out));
    assert!(!sb.config_file().exists());
}

// scenario: library-setup/Cancelled with a library set
#[test]
fn cancelled_with_a_library_set() {
    let sb = Sandbox::new("cancel-set");
    let root = sb.library("kept");
    sb.set_config(&root);
    let config = std::fs::read(sb.config_file()).unwrap();
    let before = snapshot(&root);
    let out = sb.setup(&[], "");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout(&out).contains("stays"), "{}", stdout(&out));
    assert_eq!(std::fs::read(sb.config_file()).unwrap(), config);
    assert_eq!(snapshot(&root), before);
}

// scenario: library-setup/Given folder is used
#[test]
fn given_folder_is_used_without_asking() {
    let sb = Sandbox::new("given");
    // missing, empty, then already a Data root; each time with no standard input
    let missing = sb.folder("missing");
    let empty = sb.folder("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let existing = sb.library("existing");
    let before = snapshot(&existing);
    for dir in [&missing, &empty, &existing] {
        let out = sb.setup_given(dir);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(!stdout(&out).contains("Library folder"), "{}", stdout(&out));
        assert_eq!(sb.saved().as_ref(), Some(dir));
        assert!(is_data_root(dir));
    }
    assert_eq!(snapshot(&existing), before);
}

/// The MSI (crates/merlit/wix/main.wxs) adds `\.` to the path it is given, so that a path ending in a
/// backslash does not escape the closing quote.
#[cfg(windows)]
#[test]
fn given_folder_may_end_as_the_msi_writes_it() {
    let sb = Sandbox::new("msi-path");
    for (name, end) in [("plain", r"\."), ("backslash", r"\\.")] {
        let dir = sb.folder(name);
        let out = sb.setup_given(Path::new(&format!("{}{end}", dir.display())));
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(is_data_root(&dir));
        assert_eq!(sb.saved(), Some(dir));
    }
}

// scenario: library-setup/Given folder is unusable
#[test]
fn given_folder_is_unusable() {
    let sb = Sandbox::new("unusable");
    let dir = sb.other_files("busy");
    let before = snapshot(&dir);
    let out = sb.setup_given(&dir);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("holds other files"), "{}", text(&out.stderr));
    assert_eq!(snapshot(&dir), before);
    assert_eq!(sb.saved(), None);
    // the setting already there stays
    let root = sb.library("kept");
    sb.set_config(&root);
    let config = std::fs::read(sb.config_file()).unwrap();
    let out = sb.setup_given(&dir);
    assert!(!out.status.success());
    assert_eq!(std::fs::read(sb.config_file()).unwrap(), config);
    assert_eq!(snapshot(&dir), before);
    // a file is no folder either
    let file = dir.join("notes.txt");
    let out = sb.setup_given(&file);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("not a folder"), "{}", text(&out.stderr));
}

#[test]
fn end_of_input_cancels_the_typed_prompt() {
    let sb = Sandbox::new("eof");
    // a name, then the input ends while the subfolder question is open: nothing is chosen
    let busy = sb.other_files("busy");
    let before = snapshot(&busy);
    let out = sb.setup(&[], &line(&busy));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(snapshot(&busy), before);
    assert_eq!(sb.saved(), None);
}

#[test]
fn newer_marker_format_is_refused() {
    let sb = Sandbox::new("newer");
    let dir = sb.folder("future");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(MARKER), "format = 99\n").unwrap();
    let before = snapshot(&dir);
    // given: fails
    let out = sb.setup_given(&dir);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("format 99"), "{}", text(&out.stderr));
    assert_eq!(sb.saved(), None);
    // asked: says why and asks again
    let out = sb.setup(&[], &line(&dir));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = stdout(&out);
    assert!(shown.contains("format 99") && shown.matches("Library folder").count() == 2, "{shown}");
    assert_eq!(sb.saved(), None);
    assert_eq!(snapshot(&dir), before);
}

#[test]
fn existing_merlit_data_subfolder_follows_the_same_rules() {
    // a Data root: used as it is
    let sb = Sandbox::new("sub-root");
    let dir = sb.other_files("busy");
    let sub = dir.join("Merlit-data");
    assert!(sb.command(&["data", "init", sub.to_str().unwrap()]).output().unwrap().status.success());
    std::fs::remove_file(sb.config_file()).unwrap();
    let before = snapshot(&dir);
    let out = sb.setup(&[], &format!("{}y\n", line(&dir)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(sb.saved(), Some(sub));
    assert_eq!(snapshot(&dir), before);

    // empty: made a Data root
    let sb = Sandbox::new("sub-empty");
    let dir = sb.other_files("busy");
    let sub = dir.join("Merlit-data");
    std::fs::create_dir_all(&sub).unwrap();
    let out = sb.setup(&[], &format!("{}y\n", line(&dir)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(is_data_root(&sub));
    assert_eq!(sb.saved(), Some(sub));

    // holding other files: refused, nothing changed, the folder is asked for again
    let sb = Sandbox::new("sub-busy");
    let dir = sb.other_files("busy");
    let sub = dir.join("Merlit-data");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("mine.txt"), "mine\n").unwrap();
    let before = snapshot(&dir);
    let out = sb.setup(&[], &format!("{}y\n", line(&dir)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = stdout(&out);
    assert!(shown.contains("holds other files") && shown.matches("Library folder").count() == 2, "{shown}");
    assert_eq!(sb.saved(), None);
    assert_eq!(snapshot(&dir), before);
}

#[test]
fn merlit_data_variable_is_warned_about() {
    let sb = Sandbox::new("env");
    let elsewhere = sb.folder("elsewhere");
    let dir = sb.folder("chosen");
    let out = sb.setup_env(&[], &line(&dir), &[("MERLIT_DATA", &elsewhere)]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = stdout(&out);
    assert!(shown.contains("warning: MERLIT_DATA is set") && shown.contains("overrides"), "{shown}");
    // the choice is still saved, and the variable is not what setup read
    assert_eq!(sb.saved(), Some(dir));
    assert!(!elsewhere.exists());
    // no variable, no warning
    let out = sb.setup(&[], "");
    assert!(!stdout(&out).contains("warning"), "{}", stdout(&out));
}

#[test]
fn enter_never_makes_a_library_in_place_of_one_not_found() {
    let sb = Sandbox::new("gone");
    let gone = sb.folder("not synced yet");
    sb.set_config(&gone);
    let config = std::fs::read(sb.config_file()).unwrap();
    let out = sb.setup(&[], "\n\n");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = stdout(&out);
    assert!(
        shown.contains("holds no library") && shown.contains(&format!("Library folder [{}]", gone.display())),
        "{shown}"
    );
    assert!(!gone.exists());
    assert_eq!(std::fs::read(sb.config_file()).unwrap(), config);
}

#[test]
fn relative_path_is_asked_for_again() {
    let sb = Sandbox::new("relative");
    let dir = sb.folder("full");
    let out = sb.setup(&[], &format!("y\n{}", line(&dir)));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout(&out).contains("not a full path"), "{}", stdout(&out));
    assert!(!sb.0.join("y").exists());
    assert_eq!(sb.saved(), Some(dir));
}

#[test]
fn folder_inside_a_library_is_refused() {
    let sb = Sandbox::new("nested");
    let root = sb.library("outer");
    let before = snapshot(&root);
    let out = sb.setup_given(&root.join("notes"));
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("inside the library"), "{}", text(&out.stderr));
    assert_eq!(snapshot(&root), before);
    assert_eq!(sb.saved(), None);
}

#[test]
fn unreadable_config_fails_before_a_folder_is_made() {
    let sb = Sandbox::new("bad-config");
    std::fs::create_dir_all(sb.0.join("cfg")).unwrap();
    std::fs::write(sb.config_file(), "data_root = \n").unwrap();
    let dir = sb.folder("new");
    let out = sb.setup_given(&dir);
    assert!(!out.status.success());
    assert!(!dir.exists());
    assert_eq!(std::fs::read_to_string(sb.config_file()).unwrap(), "data_root = \n");
}

/// The icon of this copy: `Merlit.lnk` on Windows, `Merlit.app` on macOS, nothing elsewhere.
fn icon_name() -> Option<&'static str> {
    if cfg!(windows) {
        Some("Merlit.lnk")
    } else if cfg!(target_os = "macos") {
        Some("Merlit.app")
    } else {
        None
    }
}

fn icons_of(sb: &Sandbox) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(sb.icons()) else { return vec![] };
    dir.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

// scenario: installation/Setup adds the Windows entry
// scenario: installation/Setup adds the macOS app
// scenario: installation/Setup again makes no duplicate
#[test]
fn setup_makes_one_icon_with_or_without_a_question() {
    let sb = Sandbox::new("icon");
    // the question, then the folder given, twice: one icon
    let out = sb.setup(&[], &line(&sb.folder("asked")));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(icons_of(&sb), icon_name().into_iter().map(String::from).collect::<Vec<_>>());
    assert_eq!(stdout(&out).contains("Merlit icon: "), icon_name().is_some(), "{}", stdout(&out));
    let out = sb.setup_given(&sb.folder("given"));
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(icons_of(&sb).len(), icon_name().iter().count());
}

// scenario: installation/Setup adds the Windows entry
#[test]
fn the_icon_is_made_when_the_folder_choice_is_cancelled() {
    let sb = Sandbox::new("icon-cancel");
    let out = sb.setup(&[], "");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(stdout(&out).contains("Cancelled"), "{}", stdout(&out));
    assert_eq!(icons_of(&sb).len(), icon_name().iter().count());
}

#[test]
fn no_icon_when_the_folder_is_refused() {
    let sb = Sandbox::new("icon-refused");
    let out = sb.setup_given(&sb.other_files("busy"));
    assert!(!out.status.success());
    assert!(icons_of(&sb).is_empty());
}

// scenario: installation/Icon failure keeps the install
#[test]
fn an_icon_that_cannot_be_made_is_a_warning_only() {
    if icon_name().is_none() {
        return;
    }
    let sb = Sandbox::new("icon-fails");
    // a file where the icon folder should be
    std::fs::write(sb.icons(), "in the way").unwrap();
    let dir = sb.folder("kept");
    for out in [sb.setup(&[], &line(&dir)), sb.setup_given(&sb.folder("kept2"))] {
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(stdout(&out).contains("warning: no Merlit icon was made"), "{}", stdout(&out));
    }
    assert!(is_data_root(&dir) && is_data_root(&sb.folder("kept2")));
    assert_eq!(sb.saved(), Some(sb.folder("kept2")));
}
