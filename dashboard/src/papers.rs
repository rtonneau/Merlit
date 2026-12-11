//! The paper files the server serves itself. The Library and the paper view (card, texts, pages,
//! citations) are read by the core (`merlit_core::papers`) through a `DiskSource`; this
//! module keeps what needs the real disk: the path of a figure, checked to stay in its folder.

use std::path::{Path, PathBuf};

/// A file directly under `papers/<folder>/assets/` (a figure); None when either name is not a
/// plain file name, the file does not exist, or it resolves outside the paper's assets.
pub fn asset_path(root: &Path, folder: &str, file: &str) -> Option<PathBuf> {
    file_in(root, folder, "assets", file)
}

/// As [`asset_path`], for `papers/<folder>/digitised/` (the Overlays of the Figures tab).
pub fn digitised_path(root: &Path, folder: &str, file: &str) -> Option<PathBuf> {
    file_in(root, folder, merlit_core::digitise::DIGITISED_DIR, file)
}

fn file_in(root: &Path, folder: &str, sub: &str, file: &str) -> Option<PathBuf> {
    if !crate::issues::safe_name(folder) || !crate::issues::safe_name(file) {
        return None;
    }
    let dir = root.join("papers").join(folder).join(sub);
    let path = dir.join(file);
    if !path.is_file() {
        return None;
    }
    match (crate::canonicalize(&path), crate::canonicalize(&dir)) {
        (Ok(p), Ok(d)) if p.starts_with(&d) => Some(path),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::DiskSource;
    use merlit_core::papers;
    use std::fs;

    fn fixture_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("tests/fixture")
    }

    fn card_count(root: &Path) -> usize {
        fs::read_dir(root.join("papers"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("card.md").is_file())
            .count()
    }

    #[test]
    fn parses_a_fixture_card() {
        let folder = "2099_Testauthor_synthetic_paper";
        let path = fixture_root().join("papers").join(folder).join("card.md");
        let p = papers::parse_card(folder, &fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(p.key, "Testauthor_2099");
        assert_eq!(p.year, Some(2099));
        assert!(p.title.starts_with("A synthetic paper"));
        assert_eq!(p.tags[0], "flash");
        assert!(p.tags.contains(&"review".to_string()));
    }

    #[test]
    fn count_matches_card_files() {
        let root = fixture_root();
        let n = card_count(&root);
        assert!(n > 0);
        let lib = papers::scan(&DiskSource::new(&root));
        assert_eq!(lib.papers.len() + lib.errors.len(), n);
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
    }

    /// The asset part of the former `detail_and_pages_of_main_and_si` (the rest is a core test).
    #[test]
    fn asset_paths_stay_inside_the_paper_assets() {
        let root = std::env::temp_dir().join(format!("merlit-assets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let d = root.join("papers/2099_T_p");
        fs::create_dir_all(d.join("assets")).unwrap();
        fs::write(d.join("card.md"), "---\nkey: T_2099\ntitle: T\n---\n").unwrap();
        fs::write(d.join("assets/img-0.jpeg"), b"jpg").unwrap();
        assert!(asset_path(&root, "2099_T_p", "img-0.jpeg").is_some());
        for bad in ["..", "../card.md", r"..\card.md", "img-9.jpeg", ""] {
            assert!(asset_path(&root, "2099_T_p", bad).is_none(), "{bad}");
        }
        assert!(asset_path(&root, "..", "img-0.jpeg").is_none());
        // digitised/ is its own folder: no file of assets/ through it, nor the reverse
        fs::create_dir_all(d.join("digitised")).unwrap();
        fs::write(d.join("digitised/fig-1.overlay.png"), b"png").unwrap();
        assert!(digitised_path(&root, "2099_T_p", "fig-1.overlay.png").is_some());
        assert!(digitised_path(&root, "2099_T_p", "img-0.jpeg").is_none() && asset_path(&root, "2099_T_p", "fig-1.overlay.png").is_none());
        for bad in ["..", "../card.md", r"..\card.md", ""] {
            assert!(digitised_path(&root, "2099_T_p", bad).is_none(), "{bad}");
        }
        let _ = fs::remove_dir_all(&root);
    }
}
