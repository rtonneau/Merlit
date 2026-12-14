//! Sets `MERLIT_BUILD_ID`: a hash of the sources the `merlit` binary and the library the
//! Dashboard links are built from (this crate's, the core's and the `merlit` crate's `src/` and
//! `Cargo.toml`; the last holds the command line, crates/merlit/src/main.rs). The
//! version alone does not change between builds, so the Dashboard compares this id, through
//! `merlit --version`, to refuse a stale installed runner (`merlit_cli::VERSION`).
//! FNV-1a 64 over the files in path order, each as its relative path and its text with CRLF read
//! as LF, so a checkout on any system gives the same id.

use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let core = here.join("../core");
    let merlit = here.join("../merlit");
    let mut paths = Vec::new();
    for (base, name) in [(&here, "cli"), (&core, "core"), (&merlit, "merlit")] {
        println!("cargo:rerun-if-changed={}", base.join("src").display());
        println!("cargo:rerun-if-changed={}", base.join("Cargo.toml").display());
        let mut found = vec![base.join("Cargo.toml")];
        files(&base.join("src"), &mut found);
        paths.extend(found.into_iter().map(|p| {
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            (format!("{name}/{rel}"), p)
        }));
    }
    paths.sort();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (rel, path) in &paths {
        let bytes = std::fs::read(path).unwrap_or_default();
        let mut text = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if !(bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n')) {
                text.push(bytes[i]);
            }
            i += 1;
        }
        feed(rel.as_bytes());
        feed(&[0]);
        feed(&(text.len() as u64).to_le_bytes());
        feed(&text);
    }
    println!("cargo:rustc-env=MERLIT_BUILD_ID={hash:016x}");
}
