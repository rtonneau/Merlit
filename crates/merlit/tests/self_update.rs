//! `merlit self-update` without an install receipt: it prints how to update and exits 0, with no
//! network. The receipt folder is `AXOUPDATER_CONFIG_PATH` (axoupdater), pointed at an empty temp dir.

use std::process::Command;

// scenario: installation/Copy without a receipt is told how to update
#[test]
fn no_receipt_prints_the_hint_and_exits_zero() {
    let dir = std::env::temp_dir().join(format!("merlit-selfupdate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for args in [&["self-update", "--check"][..], &["self-update"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_merlit"))
            .args(args)
            .current_dir(&dir)
            .env("AXOUPDATER_CONFIG_PATH", &dir)
            .env_remove("AXOUPDATER_CONFIG_WORKING_DIR")
            .output()
            .unwrap();
        let s = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success(), "{args:?}: {s}{}", String::from_utf8_lossy(&out.stderr));
        assert!(s.contains("rerun the installer"), "{s}");
        assert!(s.contains("https://github.com/rtonneau/Merlit/releases"), "{s}");
    }
}
