//! A CSL file that the user adds from the pane goes to `styles/` of the Data root.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

use axum::http::StatusCode;
use merlit_cite::styles::DIR;
use merlit_cite::{Style, StyleInfo};

use crate::service::Refusal;

/// The longest name without `.csl`.
const NAME_MAX: usize = 100;

/// The name a file gets in `styles/`: the last part of the one given, with letters, digits, points, dashes and
/// underscores only, and `.csl`.
fn file_name(given: &str) -> String {
    let last = given.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    let stem = if last.to_ascii_lowercase().ends_with(".csl") { &last[..last.len() - 4] } else { last };
    let safe: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' })
        .take(NAME_MAX)
        .collect();
    let safe = safe.trim_matches(['.', '-']);
    // names that Windows keeps for devices, whatever follows the first point
    let device = safe.split('.').next().unwrap_or_default().to_ascii_lowercase();
    let reserved = ["con", "prn", "aux", "nul"].contains(&device.as_str())
        || device.len() == 4 && (device.starts_with("com") || device.starts_with("lpt"));
    match safe {
        "" => "style.csl".into(),
        _ if reserved => format!("style-{safe}.csl"),
        _ => format!("{safe}.csl"),
    }
}

/// Keep `bytes` as a style, when Merlit can use it: 422 with the reason, and nothing stored, when not. A file of this
/// name is never replaced (409), unless it is the same: then there is nothing to do.
pub fn add(root: &Path, given: &str, bytes: &[u8]) -> Result<StyleInfo, Refusal> {
    // one at a time, from the look at the folder to the file in its place
    static ADDING: Mutex<()> = Mutex::new(());
    let file = file_name(given);
    let style = Style::parse(&file, bytes)
        .map_err(|why| Refusal::new(StatusCode::UNPROCESSABLE_ENTITY, format!("{file} cannot be used: {why}")))?;
    let _one = ADDING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = root.join(DIR);
    let failed = |e: io::Error| Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, format!("{file} was not saved: {e}"));
    fs::create_dir_all(&dir).map_err(failed)?;
    for there in fs::read_dir(&dir).map_err(failed)? {
        let there = there.map_err(failed)?;
        let name = there.file_name().to_string_lossy().into_owned();
        // two names that differ in case only are one file on Windows
        if name.eq_ignore_ascii_case(&file) {
            if fs::read(there.path()).is_ok_and(|b| b == bytes) {
                return Ok(StyleInfo { id: name, ..style.info });
            }
            return Err(Refusal::new(
                StatusCode::CONFLICT,
                format!("the library has another style in {DIR}/{name}. Give your file another name and add it again"),
            ));
        }
    }
    let tmp = dir.join(format!(".{file}.tmp"));
    let put = |mut f: File| f.write_all(bytes).and_then(|()| f.sync_all());
    File::create(&tmp).and_then(put).and_then(|()| fs::rename(&tmp, dir.join(&file))).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        failed(e)
    })?;
    Ok(style.info)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const PLAIN: &str = r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>Mine</title><id>mine</id><updated>2020-01-01T00:00:00+00:00</updated></info><citation><layout prefix="&lt;" suffix="&gt;"><text variable="title"/></layout></citation></style>"#;

    #[test]
    fn a_file_gets_a_safe_name_in_the_folder() {
        for (given, name) in [
            ("My Journal.CSL", "My-Journal.csl"),
            ("../../secret.csl", "secret.csl"),
            ("C:\\x\\..\\y.csl", "y.csl"),
            ("a.csl:stream", "a.csl-stream.csl"),
            ("..", "style.csl"),
            ("", "style.csl"),
            (".csl", "style.csl"),
            ("日本.csl", "style.csl"),
            ("con.csl", "style-con.csl"),
            ("LPT1.x.csl", "style-LPT1.x.csl"),
            ("nul\0.csl", "style-nul.csl"),
        ] {
            assert_eq!(file_name(given), name, "{given}");
        }
        assert_eq!(file_name(&"x".repeat(500)).len(), NAME_MAX + 4);
    }

    // scenario: word-citations/Unusable style file is refused
    #[test]
    fn a_style_is_checked_and_stored_whole_and_never_replaces_another() {
        let root = std::env::temp_dir().join(format!("merlit-word-styles-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for bad in ["<html/>", "", "<style"] {
            let no = add(&root, "bad.csl", bad.as_bytes()).unwrap_err();
            assert!(
                no.status == StatusCode::UNPROCESSABLE_ENTITY && no.why.starts_with("bad.csl cannot be used: "),
                "{}",
                no.why
            );
        }
        assert!(!root.join(DIR).exists(), "nothing stored");
        let info = add(&root, "..\\mine.csl", PLAIN.as_bytes()).unwrap();
        assert_eq!((info.id.as_str(), info.name.as_str(), info.bundled), ("mine.csl", "Mine", false));
        assert_eq!(add(&root, "MINE.csl", PLAIN.as_bytes()).unwrap().id, "mine.csl", "the same file again");
        let no = add(&root, "Mine.csl", PLAIN.replace("Mine", "Other").as_bytes()).unwrap_err();
        assert!(no.status == StatusCode::CONFLICT && no.why.contains("styles/mine.csl"), "{}", no.why);
        let files: Vec<_> = fs::read_dir(root.join(DIR)).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(files, ["mine.csl"], "no temporary file is left");
        assert_eq!(fs::read_to_string(root.join(DIR).join("mine.csl")).unwrap(), PLAIN);
        fs::remove_dir_all(&root).unwrap();
    }
}
