//! The Help menu: the documentation, the bug report and About. Only text and addresses here; the
//! window opens them (`window.rs`).

use std::future::Future;

/// The repository: the About address, and the base of the documentation and bug report addresses.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The documentation: the README of the repository.
pub fn documentation_url() -> String {
    format!("{REPOSITORY}#readme")
}

/// The operating system, as much as a bug report needs.
pub fn system() -> String {
    let name = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        other => other,
    };
    format!("{name} {}", std::env::consts::ARCH)
}

/// `text` percent-encoded for a query value.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The new issue form of GitHub with the bug form (`.github/ISSUE_TEMPLATE/bug_report.yml`) and
/// its `version` and `os` fields filled in: nothing else is sent, nothing of the user or the library.
pub fn bug_report_url(version: &str, system: &str) -> String {
    format!("{REPOSITORY}/issues/new?template=bug_report.yml&version={}&os={}", encode(version), encode(system))
}

/// What About says: the version, the build, the licence and the repository.
pub fn about_text(version: &str) -> String {
    format!(
        "Merlit {version}\n\nLicense: {}\nRepository: {REPOSITORY}",
        env!("CARGO_PKG_LICENSE")
    )
}

/// Show About in a system dialog that belongs to `window`, without waiting.
pub fn about(window: &tao::window::Window) -> impl Future<Output = ()> + Send + 'static {
    use rfd::{AsyncMessageDialog, MessageLevel};
    let shown = AsyncMessageDialog::new()
        .set_parent(window)
        .set_title("About Merlit")
        .set_level(MessageLevel::Info)
        .set_description(about_text(merlit_cli::VERSION))
        .show();
    async move {
        shown.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // scenario: desktop-app/Bug report opens on GitHub
    #[test]
    fn the_bug_report_address_has_the_form_the_version_and_the_system_only() {
        assert_eq!(
            bug_report_url("0.4.0 (build abc123)", "Windows x86_64"),
            "https://github.com/rtonneau/Merlit/issues/new?template=bug_report.yml&version=0.4.0%20%28build%20abc123%29&os=Windows%20x86_64"
        );
        // a value cannot add a parameter
        assert!(!bug_report_url("1&body=x", "a#b").contains("&body"));
    }

    #[test]
    fn the_bug_form_has_the_label_the_warning_and_the_fields_the_address_fills() {
        let form = include_str!("../../../.github/ISSUE_TEMPLATE/bug_report.yml");
        assert!(form.contains("labels: [bug]"));
        assert!(form.contains("This report is public"));
        for id in ["what-happened", "expected", "steps", "version", "os"] {
            assert!(form.contains(&format!("id: {id}\n")), "no field {id}");
        }
        // the address fills exactly these two
        let url = bug_report_url("1", "2");
        for id in ["&version=", "&os="] {
            assert!(url.contains(id) && form.contains(&format!("id: {}\n", &id[1..id.len() - 1])));
        }
    }

    #[test]
    fn about_shows_the_version_the_build_the_licence_and_the_repository() {
        let text = about_text("0.4.0 (build abc123)");
        assert!(text.contains("0.4.0 (build abc123)"));
        assert!(text.contains("MIT"));
        assert!(text.contains("https://github.com/rtonneau/Merlit"));
        assert!(merlit_cli::VERSION.contains("build"));
    }

    #[test]
    fn the_documentation_is_the_readme() {
        assert_eq!(documentation_url(), "https://github.com/rtonneau/Merlit#readme");
    }
}
