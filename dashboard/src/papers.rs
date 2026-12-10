//! The paper files the server serves itself. The Library and the paper view (card, texts, pages,
//! citations) are read by the core (`literarthur_core::papers`) through a `DiskSource`; this
//! module keeps what needs the real disk: the path of a figure, checked to stay in its folder.

use std::path::{Path, PathBuf};

/// A file directly under `papers/<folder>/assets/` (a figure); None when either name is not a
/// plain file name, the file does not exist, or it resolves outside the paper's assets.
pub fn asset_path(root: &Path, folder: &str, file: &str) -> Option<PathBuf> {
    file_in(root, folder, "assets", file)
}

/// As [`asset_path`], for `papers/<folder>/digitised/` (the Overlays of the Figures tab).
pub fn digitised_path(root: &Path, folder: &str, file: &str) -> Option<PathBuf> {
    file_in(root, folder, literarthur_core::digitise::DIGITISED_DIR, file)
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
    use literarthur_core::{citations, papers};
    use std::fs;

    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn card_count(root: &Path) -> usize {
        fs::read_dir(root.join("papers"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("card.md").is_file())
            .count()
    }

    #[test]
    fn parses_real_card() {
        let folder = "2020_Cui_Destruction_Per_Polyfluoroalkyl_Substances_PFAS";
        let path = repo_root().join("papers").join(folder).join("card.md");
        let p = papers::parse_card(folder, &fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(p.key, "Cui_2020");
        assert_eq!(p.year, Some(2020));
        assert!(p.title.starts_with("Destruction of Per- and Polyfluoroalkyl"));
        assert_eq!(p.tags[0], "pfas");
        assert!(p.tags.contains(&"review".to_string()));
    }

    #[test]
    fn count_matches_card_files() {
        let root = repo_root();
        let n = card_count(&root);
        assert!(n > 0);
        let lib = papers::scan(&DiskSource::new(&root));
        assert_eq!(lib.papers.len() + lib.errors.len(), n);
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
    }

    #[test]
    fn real_base_gao_cites_cui_and_winchell_not_itself() {
        let root = repo_root();
        let src = DiskSource::new(&root);
        let base = citations::base_papers(&src);
        let gao = base.iter().find(|p| p.key == "Gao_2020").unwrap().folder.clone();
        let cui = base.iter().find(|p| p.key == "Cui_2020").unwrap().folder.clone();
        let g = citations::for_paper(&src, &base, &gao);
        let ns: Vec<u32> = g.cites.iter().filter(|c| c.key == "Cui_2020").map(|c| c.n).collect();
        assert_eq!(ns, vec![54, 70]);
        let c = citations::for_paper(&src, &base, &cui);
        assert!(c.cited_by.iter().any(|x| x.key == "Gao_2020"));
        let win = base.iter().find(|p| p.key.starts_with("Winchell")).unwrap().folder.clone();
        let w = citations::for_paper(&src, &base, &win);
        assert!(w.cites.iter().all(|x| x.folder != win));
        assert!(w.cited_by.iter().all(|x| x.folder != win));
    }

    /// The asset part of the former `detail_and_pages_of_main_and_si` (the rest is a core test).
    #[test]
    fn asset_paths_stay_inside_the_paper_assets() {
        let root = std::env::temp_dir().join(format!("literarthur-assets-{}", std::process::id()));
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
