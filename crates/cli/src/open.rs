//! What the App window is asked to show: `merlit app --open=<target>`, from the Word pane. A target is a name in
//! this library, never a path or an address. It comes from other programs, so the window looks it up before it shows it.

use std::fmt;
use std::path::Path;

use merlit_core::issues::safe_name;
use serde::Serialize;

use crate::references;

/// The option of `merlit app` that carries a [`Target`]; always one argument, `--open=<target>`.
pub const OPTION: &str = "--open=";

const PAPER: &str = "paper:";
const REFERENCE: &str = "reference:";

/// As JSON, what the page gets: `{"paper": "<folder>"}` or `{"reference": "<key>"}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// The folder of a paper, in `papers/`.
    Paper(String),
    /// The key of a Listed reference.
    Reference(String),
}

/// What [`Target::parse`] reads.
impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Paper(folder) => write!(f, "{PAPER}{folder}"),
            Target::Reference(key) => write!(f, "{REFERENCE}{key}"),
        }
    }
}

impl Target {
    /// None when `text` is no target.
    pub fn parse(text: &str) -> Option<Target> {
        if let Some(folder) = text.strip_prefix(PAPER) {
            return safe_name(folder).then(|| Target::Paper(folder.into()));
        }
        let key = text.strip_prefix(REFERENCE)?;
        (!key.is_empty() && !key.chars().any(char::is_control)).then(|| Target::Reference(key.into()))
    }

    /// Does the library `root` have it, by exactly this name?
    pub fn is_in(&self, root: &Path) -> bool {
        match self {
            // listed, not only opened: Windows opens `NAME` and `name.` for `name` too
            Target::Paper(folder) => {
                let papers = root.join("papers");
                safe_name(folder)
                    && std::fs::read_dir(&papers)
                        .is_ok_and(|all| all.flatten().any(|e| e.file_name() == folder.as_str()))
                    && papers.join(folder).join("card.md").is_file()
            }
            Target::Reference(key) => references::read(root).is_ok_and(|doc| doc.refs.get(key).is_some()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_is_a_name_of_this_library_and_nothing_else() {
        let root = std::env::temp_dir().join(format!("merlit-open-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for folder in ["papers/2020_Doe", "papers/--data", "papers/no card"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for card in ["card.md", "papers/2020_Doe/card.md", "papers/--data/card.md"] {
            std::fs::write(root.join(card), "").unwrap();
        }
        std::fs::write(root.join(references::FILE), "@misc{Roe_2005,\n  title = {Handbook},\n}\n").unwrap();

        for there in ["paper:2020_Doe", "paper:--data", "reference:Roe_2005"] {
            let target = Target::parse(there).unwrap();
            assert_eq!(target.to_string(), there);
            assert!(target.is_in(&root), "{there}");
        }
        for unknown in [
            "paper:2021_Doe",
            "paper:2020_doe",
            "paper:2020_Doe.",
            "paper:no card",
            "reference:roe_2005",
            "reference:../x",
        ] {
            assert!(!Target::parse(unknown).unwrap().is_in(&root), "{unknown}");
        }
        for malformed in [
            "",
            "2020_Doe",
            "paper:",
            "reference:",
            "paper:..",
            "paper:../papers/2020_Doe",
            "paper:C:\\x",
            "paper:\\\\host\\x",
            "Paper:2020_Doe",
            "paper:https://x.example",
            "https://x.example",
            "--data=x",
            "reference:a\nb",
            "paper:2020_Doe\0",
        ] {
            assert_eq!(Target::parse(malformed), None, "{malformed:?}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
