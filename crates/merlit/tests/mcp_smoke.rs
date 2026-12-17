//! Smoke test of `merlit mcp` (the Dashboard link's MCP bridge) against a real Dashboard server
//! (formerly `test_smoke_against_a_real_dashboard_server` in tests/test_dashboard_mcp.py).
//!
//! The server is `merlit dashboard` (`CARGO_BIN_EXE_merlit`). It runs on a free loopback port over a
//! temporary copy of tests/fixture, with stub launchers that only note a run in a `.ran` file; the
//! bridge is driven in process (`Bridge::call`, the code `merlit mcp` runs for each `tools/call`).
//! The stdio side is tested in mcp.rs.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use merlit_cli::mcp::Bridge;
use merlit_cli::pyjson::Value as V;

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const KEY: &str = "Testauthor_2099";

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A request without the agent header, as the tab sends it (pause, resume, health): the status.
fn plain(port: u16, method: &str, path: &str) -> std::io::Result<u16> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    let mut answer = String::new();
    s.read_to_string(&mut answer)?;
    Ok(answer.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0))
}

/// The temporary base and the server on it; dropping it stops the server and removes the base.
struct Bed {
    dir: PathBuf,
    server: Child,
}

impl Drop for Bed {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn call(b: &Bridge, tool: &str, args: V) -> V {
    b.call(&V::str(tool), Some(&args))
}

fn text(r: &V) -> String {
    r.get("content")
        .and_then(V::as_arr)
        .unwrap()
        .iter()
        .map(|c| c.get("text").and_then(V::as_str).unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

fn second(r: &V) -> String {
    r.get("content").and_then(V::as_arr).unwrap()[1].get("text").and_then(V::as_str).unwrap().to_string()
}

fn is_error(r: &V) -> bool {
    matches!(r.get("isError"), Some(V::Bool(true)))
}

fn body(r: &V) -> V {
    assert!(!is_error(r), "{}", text(r));
    let first = r.get("content").and_then(V::as_arr).unwrap()[0].get("text").and_then(V::as_str).unwrap();
    V::parse(first).unwrap()
}

fn rows<'a>(v: &'a V, key: &str) -> &'a Vec<V> {
    v.get(key).and_then(V::as_arr).unwrap_or_else(|| panic!("no {key} in {}", v.dumps()))
}

fn s<'a>(v: &'a V, key: &str) -> Option<&'a str> {
    v.get(key).and_then(V::as_str)
}

fn j(text: &str) -> V {
    V::parse(text).unwrap()
}

// scenario: agent-link/No open Dashboard refuses the command
// scenario: agent-link/Paused agent is refused
#[test]
fn smoke_against_a_real_dashboard_server() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("merlit-mcp-smoke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let base = dir.join("base");
    copy_dir(&repo.join("tests").join("fixture"), &base);
    let stubs = dir.join("stubs");
    std::fs::create_dir_all(&stubs).unwrap();
    for name in ["ingest", "generate"] {
        std::fs::write(
            stubs.join(format!("{name}.py")),
            "import pathlib, sys\npathlib.Path(__file__).with_suffix('.ran').write_text(' '.join(sys.argv[1:]))\n",
        )
        .unwrap();
    }
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    assert_ne!(port, 7878); // the user's Dashboard: never called
    let server = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(["dashboard", "--port", &port.to_string(), "--root"])
        .arg(&base)
        .args(["--launcher", "no-such-batch-launcher", "--ingest-launcher"])
        .arg(format!("python {}", stubs.join("ingest.py").display()))
        .arg("--generator")
        .arg(format!("python {}", stubs.join("generate.py").display()))
        .current_dir(&base)
        .env("GIT_CEILING_DIRECTORIES", &dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut bed = Bed { dir: dir.clone(), server };
    let end = Instant::now() + Duration::from_secs(60);
    while plain(port, "GET", "/api/health").ok() != Some(200) {
        assert!(Instant::now() < end && bed.server.try_wait().unwrap().is_none(), "the Dashboard server did not start");
        std::thread::sleep(Duration::from_millis(200));
    }
    let b = Bridge::new(Some(&format!("http://127.0.0.1:{port}")), dir.clone());
    let tags_file = || std::fs::read_to_string(base.join("tags.toml")).unwrap();

    let st = body(&call(&b, "link_status", j("{}")));
    assert_eq!(st.get("paused"), Some(&V::Bool(false)));
    assert!(rows(&st, "tabs").is_empty() && st.get("target") == Some(&V::Null));
    assert!(s(&st, "note").unwrap().contains("No Dashboard tab"));
    let papers = body(&call(&b, "list_papers", j("{}")));
    let keys: Vec<&str> = rows(&papers, "papers").iter().map(|p| s(p, "key").unwrap()).collect();
    assert_eq!(keys, vec![KEY]);
    let card = body(&call(&b, "read_card", V::obj([("paper", V::str(KEY)), ("fields", V::Bool(true))])));
    assert!(s(&card, "card").unwrap().contains("Synthetic card used only by the test suite"));
    let year = card.get("fields").and_then(|f| f.get("year")).unwrap();
    assert!(year == &V::Int(2099) || year == &V::str("2099"), "{}", year.dumps());
    let page = call(&b, "read_page", V::obj([("paper", V::str(KEY)), ("page", V::Int(1))]));
    assert_eq!(s(&body(&page), "cite_as"), Some("PDF p. 1"));
    assert!(!second(&page).trim().is_empty());
    let si =
        call(&b, "read_page", V::obj([("paper", V::str(KEY)), ("page", V::Int(1)), ("supplement", V::Bool(true))]));
    assert!(second(&si).contains("Supplementary information"));
    let whole = call(&b, "read_text", V::obj([("paper", V::str(FOLDER))]));
    assert_eq!(s(&body(&whole), "file"), Some(format!("{FOLDER}.lite.md").as_str()));
    assert!(second(&whole).contains("<!-- page 1 -->"));
    let hits = body(&call(&b, "search", j(r#"{"query": "Supplementary"}"#)));
    assert!(hits.get("total").and_then(V::as_int).unwrap() >= 1);
    assert!(rows(&hits, "hits").iter().any(|h| s(h, "paper") == Some(FOLDER)));
    let issues = body(&call(&b, "list_issues", j("{}")));
    let ids: Vec<&str> = rows(&issues, "issues").iter().map(|i| s(i, "id").unwrap()).collect();
    assert_eq!(ids, vec!["example_issue"]);
    let issue = body(&call(&b, "read_issue", j(r#"{"issue": "example_issue"}"#)));
    assert_eq!(issue.get("issue").and_then(|i| s(i, "title")), Some("Example issue"));
    assert!(rows(&body(&call(&b, "list_tags", j("{}"))), "tags").iter().any(|t| s(t, "name") == Some("flash")));
    assert!(body(&call(&b, "list_authors", j("{}"))).get("authors").is_some_and(|a| a != &V::Null));
    assert!(body(&call(&b, "list_tasks", j("{}"))).get("tasks").is_some());

    // no tab: screen tools and Confirm requests are refused with the server's reason
    for (tool, args) in [
        ("screen_read", "{}"),
        ("screen_view", r#"{"view": "Issues"}"#),
        ("confirm_batch", "{}"),
        ("confirm_mark_done", r#"{"issue": "example_issue"}"#),
    ] {
        let r = call(&b, tool, j(args));
        assert!(is_error(&r) && text(&r).contains("no Dashboard tab is connected"), "{tool}: {}", text(&r));
    }
    // refused by the server's agent rules, reason passed through
    let r = call(&b, "confirm_outcome", j(r#"{"id": "nope"}"#));
    assert!(is_error(&r) && text(&r).contains("404"), "{}", text(&r));

    // an apply-at-once write, listed in the activity list
    let r = call(&b, "add_tag", j(r#"{"name": "smoke-tag", "description": "from the bridge"}"#));
    assert!(rows(&body(&r), "tags").iter().any(|t| s(t, "name") == Some("smoke-tag")), "{}", text(&r));
    assert!(tags_file().contains("smoke-tag"));
    let r = call(&b, "describe_tag", j(r#"{"name": "smoke-tag", "description": "described"}"#));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(tags_file().contains(r#"smoke-tag = "described""#));
    // a Collection, from its creation to the papers it shows; what is closed to agents has no tool
    let made = body(&call(&b, "create_collection", j(r#"{"name": "Smoke"}"#)));
    let id = s(&made, "id").unwrap().to_string();
    let with = |field: &str, value: V| V::obj([("collection", V::Str(id.clone())), (field, value)]);
    body(&call(&b, "rename_collection", with("name", V::str("Renamed"))));
    body(&call(&b, "add_to_collection", with("papers", V::Arr(vec![V::str(KEY)]))));
    let listed = body(&call(&b, "list_collections", with("limit", V::Int(5))));
    assert_eq!((s(&listed, "name"), rows(&listed, "papers").as_slice()), (Some("Renamed"), &[V::str(FOLDER)][..]));
    body(&call(&b, "remove_from_collection", with("papers", V::Arr(vec![V::str(KEY)]))));
    assert!(rows(&body(&call(&b, "list_collections", j("{}"))), "collections")
        .iter()
        .all(|c| rows(c, "papers").is_empty()));
    let r = call(&b, "create_collection", V::obj([("name", V::str("a\u{200b}b"))]));
    assert!(is_error(&r) && text(&r).contains("U+200B"), "{}", text(&r));
    // an author name with a space and a slash reaches its route whole
    let r = call(&b, "edit_author", j(r#"{"name": "No/Such Author", "email": ""}"#));
    assert!(is_error(&r) && text(&r).contains("no such author"), "{}", text(&r));
    let activity = body(&call(&b, "link_status", j(r#"{"activity": 50}"#)));
    assert!(
        rows(&activity, "activity").iter().any(|e| s(e, "action") == Some("add tag") && s(e, "outcome") == Some("ok")),
        "{}",
        activity.dumps()
    );

    // paused by the user (the tab's own route): every tool is refused with the reason
    assert_eq!(plain(port, "POST", "/api/link/pause").unwrap(), 200);
    for (tool, args) in [("list_papers", "{}"), ("link_status", "{}"), ("add_tag", r#"{"name": "paused-tag"}"#)] {
        let r = call(&b, tool, j(args));
        assert!(is_error(&r) && text(&r).contains("the user paused the Dashboard link"), "{tool}: {}", text(&r));
    }
    assert_eq!(plain(port, "POST", "/api/link/resume").unwrap(), 200);
    assert!(!is_error(&call(&b, "list_tags", j("{}"))));
    assert!(!tags_file().contains("paused-tag"));
    // no Ingest run or generator was started
    let ran: Vec<_> = std::fs::read_dir(&stubs)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "ran"))
        .collect();
    assert!(ran.is_empty(), "{ran:?}");
    let _ = bed.server.kill();
}
