//! Which addresses the App window may show: the Dashboard only. Anything else goes to the
//! default browser.

/// The address (`host:port`) of a `http://` URL, lower-cased; `None` for another scheme.
fn http_authority(url: &str) -> Option<String> {
    let rest = url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://")).map(|_| &url[7..])?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some(rest[..end].to_ascii_lowercase())
}

/// True when the window may navigate to `url`: the Dashboard's own address (`own`, `host:port`).
/// Another port, another site or another scheme is not the Dashboard.
pub fn stays_in_window(url: &str, own: &str) -> bool {
    // A page or script of the Dashboard itself (about:blank, a blob or data URL) is not a site.
    if url.starts_with("about:") || url.starts_with("blob:") || url.starts_with("data:") {
        return true;
    }
    is_dashboard(url, own)
}

/// True when `url` is a page of the Dashboard itself: only that one may send the window a message.
pub fn is_dashboard(url: &str, own: &str) -> bool {
    http_authority(url).is_some_and(|a| a == own.to_ascii_lowercase())
}

/// What to do with an address the window is asked to show.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Show it in the window.
    Stay,
    /// Open it in the default browser; the window stays where it is.
    Browser,
}

/// A navigation of the window itself (a link, a redirect).
pub fn navigation(url: &str, own: &str) -> Decision {
    if stays_in_window(url, own) {
        Decision::Stay
    } else {
        Decision::Browser
    }
}

/// A request for a new window (`target="_blank"`, `window.open`): the App window shows one
/// Dashboard, so it never opens another, even for the Dashboard's own address.
pub fn new_window(_url: &str, _own: &str) -> Decision {
    Decision::Browser
}

/// Open `url` in the default browser. Only `http` and `https` go out: the Dashboard has no
/// business starting a file or a program.
pub fn open_in_browser(url: &str) {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "127.0.0.1:7878";

    // scenario: desktop-app/External link opens in the browser
    #[test]
    fn the_dashboards_own_address_stays_in_the_window() {
        assert!(stays_in_window("http://127.0.0.1:7878/", OWN));
        assert!(stays_in_window("http://127.0.0.1:7878/api/papers?x=1#top", OWN));
        assert!(stays_in_window("http://127.0.0.1:7878", OWN));
        assert!(stays_in_window("about:blank", OWN));
    }

    #[test]
    fn another_port_leaves_the_window() {
        assert!(!stays_in_window("http://127.0.0.1:7879/", OWN));
        assert!(!stays_in_window("http://127.0.0.1/", OWN));
    }

    #[test]
    fn another_site_leaves_the_window() {
        assert!(!stays_in_window("https://orcid.org/0000-0002-1825-0097", OWN));
        assert!(!stays_in_window("http://127.0.0.1:7878.evil.example/", OWN));
        assert!(!stays_in_window("http://127.0.0.1:7878@evil.example/", OWN));
        assert!(!stays_in_window("https://127.0.0.1:7878/", OWN));
        assert!(!stays_in_window("file:///C:/Windows/notepad.exe", OWN));
    }

    #[test]
    fn a_new_window_always_goes_to_the_browser() {
        assert_eq!(new_window("https://orcid.org/0000-0002-1825-0097", OWN), Decision::Browser);
        assert_eq!(new_window("http://127.0.0.1:7878/", OWN), Decision::Browser);
        assert_eq!(navigation("http://127.0.0.1:7878/", OWN), Decision::Stay);
        assert_eq!(navigation("https://orcid.org/", OWN), Decision::Browser);
    }

    #[test]
    fn only_web_addresses_are_opened() {
        // Nothing to observe without starting a browser: the call returns without panicking.
        open_in_browser("file:///C:/Windows/notepad.exe");
        open_in_browser("javascript:alert(1)");
    }
}
