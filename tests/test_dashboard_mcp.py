"""Tests of tools/base/dashboard_mcp.py, the Dashboard link's MCP bridge.

The bridge runs as a subprocess and is driven over stdio, against a fake Dashboard server (an
http.server on a free loopback port). The smoke test runs it against a real Dashboard server binary
(dashboard/target/debug or release, or LITERARTHUR_DASHBOARD_BIN) on a temporary copy of the Fixture
base, on a free port with stub launchers. No test reaches the user's Dashboard on port 7878, the
network, a viewer, a Publish, a Batch or an Ingest run.
"""
import http.client
import http.server
import importlib.util
import json
import os
import queue
import shutil
import socket
import subprocess
import sys
import threading
import time
import urllib.parse
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
REPO = TESTS.parent
BRIDGE = REPO / "tools" / "base" / "dashboard_mcp.py"
spec = importlib.util.spec_from_file_location("dashboard_mcp", BRIDGE)
mcp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mcp)

FOLDER = "2099_Testauthor_synthetic_paper"
KEY = "Testauthor_2099"
USER_PORT = 7878  # the user's Dashboard: never called


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    assert port != USER_PORT
    return port


# ------------------------------------------------------------------ fake Dashboard server
class Fake:
    """An HTTP server on a free loopback port that records every request and answers from `routes`:
    {(method, path without query): fn(req) -> (status, body[, headers])}; `prefixes` the same by prefix."""

    def __init__(self, routes=None, prefixes=None):
        self.routes = dict(routes or {})
        self.prefixes = dict(prefixes or {})
        self.requests = []
        fake = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *a):
                pass

            def handle_one(self):
                n = int(self.headers.get("Content-Length") or 0)
                body = self.rfile.read(n) if n else b""
                path, _, q = self.path.partition("?")
                req = {"method": self.command, "raw": self.path, "path": path, "query": urllib.parse.parse_qs(q),
                       "headers": {k.lower(): v for k, v in self.headers.items()}, "body": body}
                req["json"] = json.loads(body) if body else None
                fake.requests.append(req)
                fn = fake.routes.get((self.command, path))
                if fn is None:
                    fn = next((f for (m, p), f in fake.prefixes.items() if m == self.command and path.startswith(p)), None)
                out = fn(req) if fn else (404, {"error": "fake: no route %s %s" % (self.command, path)})
                status, value, headers = (out + ({},))[:3]
                data = value.encode("utf-8") if isinstance(value, str) else json.dumps(value).encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", "text/plain" if isinstance(value, str) else "application/json")
                self.send_header("Content-Length", str(len(data)))
                for k, v in headers.items():
                    self.send_header(k, v)
                self.end_headers()
                try:
                    self.wfile.write(data)
                except ConnectionError:
                    pass  # the client stopped reading (the byte-limit test)

            do_GET = do_POST = do_PUT = do_DELETE = do_HEAD = handle_one

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        assert self.port != USER_PORT
        self.url = "http://127.0.0.1:%d" % self.port
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def const(status, value, headers=None):
    return lambda req: (status, value, headers or {})


PAPER_ROW = {"folder": FOLDER, "key": KEY, "title": "A synthetic paper", "year": 2099, "tags": ["flash"],
             "authors": ["Testauthor A."], "added": "2026-11-23"}


def standard_routes():
    """Plausible answers for every route the tools use."""
    def confirm(req):
        return 200, {"id": "c1", "action": req["json"]["action"], "summary": "do it", "tab": "t1", "state": "pending",
                     "reason": "", "result": None, "createdAt": 1, "expiresAt": 2, "endedAt": 0, "preview": {"x": 1}}
    p = "/api/papers/" + FOLDER
    return {
        ("GET", "/api/papers"): const(200, {"papers": [PAPER_ROW], "errors": []}),
        ("GET", "/api/link/status"): const(200, {"paused": False, "agentConnected": True, "agentRecentMs": 1,
                                                  "tabs": [{"id": "t1", "focused_at": 1}], "freeChannels": 3,
                                                  "target": "t1", "activity": [{"action": "a%d" % i} for i in range(30)],
                                                  "changes": [], "changesDroppedAt": 0, "confirm": None}),
        ("GET", "/api/link/screen"): const(200, {"tab": "t1", "screen": {"view": "Library"}}),
        ("POST", "/api/link/command"): lambda req: (200, {"tab": "t1", "result": {"screen": {"view": "Library"}}}),
        ("GET", "/api/search"): const(200, {"query": "q", "total": 1, "indexedFiles": 1, "hits": [
            {"file": "f", "paper": FOLDER, "kind": "text", "page": 1, "offset": 5, "before": "b", "matched": "m",
             "after": "a"}]}),
        ("GET", p): const(200, {"paper": PAPER_ROW, "card": "card body", "lite_file": FOLDER + ".lite.md",
                                "pages": [1, 2], "si_file": None, "si_pages": [], "references": "refs",
                                "citations": {}}),
        ("GET", p + "/meta"): const(200, {"folder": FOLDER, "key": KEY, "fields": {"title": "T"}, "tags": ["flash"]}),
        ("GET", p + "/page"): const(200, {"page": 1, "si": False, "text": "page text"}),
        ("GET", p + "/text"): const(200, {"si": False, "file": FOLDER + ".lite.md", "text": "whole text"}),
        ("GET", "/api/issues"): const(200, {"issues": [{"id": "i1", "status": "open", "paper": FOLDER, "severity": "error",
                                                        "title": "t", "body": "long body", "raised_by": None,
                                                        "task": None}], "errors": []}),
        ("GET", "/api/issues/i1"): const(200, {"issue": {"id": "i1"}, "context": {"passage": "p"}}),
        ("GET", "/api/tasks"): const(200, {"tasks": [], "errors": [], "selection": []}),
        ("GET", "/api/tasks/log"): const(200, {"log": None}),
        ("GET", "/api/tags"): const(200, {"tags": [{"name": "flash", "description": "", "cards": []}]}),
        ("GET", "/api/authors"): const(200, {"authors": [{"name": "Testauthor A.", "full_name": "Ann Testauthor"},
                                                         {"name": "Example B.", "full_name": None}]}),
        ("GET", "/api/viewers"): const(200, {"viewers": [{"id": "pdfcraft"}], "last": "pdfcraft"}),
        ("GET", "/api/publish"): const(200, {"branch": "main", "files": [], "ahead": 0, "busy": False}),
        ("GET", "/api/ingest/scan"): const(200, {"papers": [], "supplements": [], "budget": 3}),
        ("GET", "/api/ingest/status"): const(200, {"run": None}),
        ("PUT", p + "/meta"): const(200, {"meta": {}, "changed": ["title"], "key_warning": None}),
        ("POST", "/api/authors/fetch"): const(200, {"proposals": [], "conflicts": [], "errors": []}),
        ("POST", "/api/authors/accept"): const(200, {"authors": [], "author": None, "changed": []}),
        ("POST", "/api/tags"): const(201, {"tags": [], "changed": ["new-tag"]}),
        ("PUT", "/api/tags/flash"): const(200, {"tags": [], "changed": []}),
        ("POST", "/api/issues/i1/task"): const(200, {"results": []}),
        ("PUT", "/api/tasks/selection"): lambda req: (200, {"selection": req["json"]["tasks"]}),
        ("POST", p + "/open"): const(200, {"opened": "x.pdf", "viewer": "pdfcraft", "label": "PdfCraft"}),
        ("POST", "/api/link/confirm"): confirm,
        ("GET", "/api/link/confirm/c1"): const(200, {"id": "c1", "action": "publish", "summary": "s", "state": "done",
                                                     "reason": "", "result": {"commit": "abc"}, "createdAt": 1,
                                                     "expiresAt": 2, "endedAt": 3, "preview": {"files": []}}),
    }


AUTHOR_PREFIX = {("PUT", "/api/authors/"): const(200, {"authors": [], "author": {}, "changed": []})}


@pytest.fixture
def fake():
    f = Fake(standard_routes(), AUTHOR_PREFIX)
    yield f
    f.close()


# ------------------------------------------------------------------ the bridge over stdio
class Bridge:
    def __init__(self, url, cwd, extra_env=None, drop_url=False):
        env = dict(os.environ)
        for k in ("PYTHONUTF8", "PYTHONIOENCODING", "HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "https_proxy",
                  "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy"):
            env.pop(k, None)
        env["PYTHONIOENCODING"] = "cp1252"  # a legacy code page: the bridge must speak UTF-8 anyway
        env["PYTHONUTF8"] = "0"
        if drop_url:
            env.pop(mcp.URL_ENV, None)
        else:
            env[mcp.URL_ENV] = url
        env.update(extra_env or {})
        self.proc = subprocess.Popen([sys.executable, str(BRIDGE)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, cwd=str(cwd), env=env)
        self.lines = queue.Queue()
        self.bad = []  # stdout lines that are not JSON-RPC
        self.stderr = []
        self.next = 0
        self.pending = {}
        threading.Thread(target=self._read, daemon=True).start()
        threading.Thread(target=lambda: self.stderr.extend(self.proc.stderr), daemon=True).start()

    def _read(self):
        for raw in self.proc.stdout:
            try:
                msg = json.loads(raw.decode("utf-8"))
                assert msg.get("jsonrpc") == "2.0"
            except Exception:
                self.bad.append(raw)
                continue
            self.lines.put(msg)

    def write(self, data):
        self.proc.stdin.write(data)
        self.proc.stdin.flush()

    def send(self, method, params=None, rid=True):
        msg = {"jsonrpc": "2.0", "method": method}
        if rid:
            self.next += 1
            msg["id"] = self.next
        if params is not None:
            msg["params"] = params
        self.write((json.dumps(msg, ensure_ascii=False) + "\n").encode("utf-8"))
        return msg.get("id")

    def wait(self, rid, timeout=30):
        end = time.monotonic() + timeout
        while rid not in self.pending:
            left = end - time.monotonic()
            if left <= 0:
                raise AssertionError("no answer to request %s" % rid)
            try:
                msg = self.lines.get(timeout=left)
            except queue.Empty:
                continue
            self.pending[msg.get("id")] = msg
        return self.pending.pop(rid)

    def rpc(self, method, params=None, timeout=30):
        return self.wait(self.send(method, params), timeout)

    def init(self, version="2025-06-18"):
        r = self.rpc("initialize", {"protocolVersion": version, "capabilities": {},
                                    "clientInfo": {"name": "test", "version": "0"}})
        self.send("notifications/initialized", rid=False)
        return r["result"]

    def call(self, tool, args=None, timeout=30):
        r = self.rpc("tools/call", {"name": tool, "arguments": args or {}}, timeout)
        assert "result" in r, r
        return r["result"]

    def close(self):
        try:
            self.proc.stdin.close()
            self.proc.wait(10)
        except Exception:
            self.proc.kill()
        assert not self.bad, "stdout held non-protocol output: %r" % self.bad


@pytest.fixture
def bridge(fake, tmp_path):
    made = []

    def start(url=None, **kw):
        b = Bridge(url or fake.url, tmp_path, **kw)
        b.init()
        made.append(b)
        return b
    yield start
    for b in made:
        b.close()


def text(result):
    return "\n".join(c["text"] for c in result["content"])


def body(result):
    assert not result.get("isError"), text(result)
    return json.loads(result["content"][0]["text"])


# Valid arguments for every tool, and the request it must end with.
P = "/api/papers/" + FOLDER
SAMPLES = {
    "link_status": ({}, "GET", "/api/link/status"),
    "screen_read": ({}, "GET", "/api/link/screen"),
    "screen_view": ({"view": "Issues"}, "POST", "/api/link/command"),
    "screen_filter": ({"tag": "flash"}, "POST", "/api/link/command"),
    "screen_search": ({"text": "radiolysis"}, "POST", "/api/link/command"),
    "screen_open_paper": ({"paper": KEY, "page": 2, "tab": "text", "part": "main"}, "POST", "/api/link/command"),
    "screen_open_issue": ({"issue": "i1"}, "POST", "/api/link/command"),
    "screen_refresh": ({}, "POST", "/api/link/command"),
    "search": ({"query": "flash"}, "GET", "/api/search"),
    "list_papers": ({"tag": "flash"}, "GET", "/api/papers"),
    "read_card": ({"paper": KEY, "fields": True}, "GET", P + "/meta"),
    "read_page": ({"paper": KEY, "page": 1}, "GET", P + "/page"),
    "read_text": ({"paper": FOLDER, "supplement": True}, "GET", P + "/text"),
    "list_issues": ({"status": "open"}, "GET", "/api/issues"),
    "read_issue": ({"issue": "i1"}, "GET", "/api/issues/i1"),
    "list_tasks": ({"log": True}, "GET", "/api/tasks/log"),
    "list_tags": ({}, "GET", "/api/tags"),
    "list_authors": ({"text": "test"}, "GET", "/api/authors"),
    "list_viewers": ({}, "GET", "/api/viewers"),
    "publish_status": ({}, "GET", "/api/publish"),
    "ingest_scan": ({}, "GET", "/api/ingest/scan"),
    "ingest_status": ({}, "GET", "/api/ingest/status"),
    "edit_card": ({"paper": KEY, "fields": {"title": "New"}}, "PUT", P + "/meta"),
    "edit_author": ({"name": "Testauthor A.", "orcid": "0000-0002-1825-0097"}, "PUT", "/api/authors/Testauthor%20A."),
    "fetch_author_details": ({"author": "Testauthor A."}, "POST", "/api/authors/fetch"),
    "save_author_proposals": ({"proposals": [{"name": "Testauthor A.", "field": "orcid",
                                              "proposed": "0000-0002-1825-0097", "source": "crossref"}]},
                              "POST", "/api/authors/accept"),
    "add_tag": ({"name": "new-tag", "description": "d"}, "POST", "/api/tags"),
    "describe_tag": ({"name": "flash", "description": "FLASH effect"}, "PUT", "/api/tags/flash"),
    "make_issue_task": ({"issue": "i1"}, "POST", "/api/issues/i1/task"),
    "select_tasks": ({"tasks": ["a", "b"]}, "PUT", "/api/tasks/selection"),
    "open_pdf": ({"paper": KEY, "supplement": True}, "POST", P + "/open"),
    "confirm_publish": ({}, "POST", "/api/link/confirm"),
    "confirm_ingest": ({"pdfs": ["papers/x.pdf"]}, "POST", "/api/link/confirm"),
    "confirm_batch": ({"ocr_cap": 5}, "POST", "/api/link/confirm"),
    "confirm_ruling": ({"issue": "i1", "text": "Keep the value."}, "POST", "/api/link/confirm"),
    "confirm_mark_done": ({"issue": "i1"}, "POST", "/api/link/confirm"),
    "confirm_tag_rename": ({"tag": "flash", "name": "uhdr"}, "POST", "/api/link/confirm"),
    "confirm_tag_remove": ({"tag": "flash"}, "POST", "/api/link/confirm"),
    "confirm_author_rename": ({"author": "Example B.", "name": "Testauthor A.", "merge": True}, "POST",
                              "/api/link/confirm"),
    "confirm_outcome": ({"id": "c1"}, "GET", "/api/link/confirm/c1"),
}

READS = {"link_status", "screen_read", "search", "list_papers", "read_card", "read_page", "read_text", "list_issues",
         "read_issue", "list_tasks", "list_tags", "list_authors", "list_viewers", "publish_status", "ingest_scan",
         "ingest_status", "confirm_outcome"}
SCREENS = {"screen_view", "screen_filter", "screen_search", "screen_open_paper", "screen_open_issue", "screen_refresh"}
AT_ONCE = {"edit_card", "edit_author", "fetch_author_details", "save_author_proposals", "add_tag", "describe_tag",
           "make_issue_task", "select_tasks", "open_pdf"}
CLICKS = {"confirm_publish", "confirm_ingest", "confirm_batch", "confirm_ruling", "confirm_mark_done",
          "confirm_tag_rename", "confirm_tag_remove", "confirm_author_rename"}
FORBIDDEN_PREFIXES = ("/api/settings", "/api/keys", "/api/crossref", "/api/openalex", "/api/ingest/upload",
                      "/api/ingest/remove", "/api/ingest/start", "/api/publish/", "/api/tasks/start",
                      "/api/tasks/from-issues", "/api/link/pause", "/api/link/resume", "/api/link/events",
                      "/api/link/tabs")


# ------------------------------------------------------------------ protocol
def test_initialize_negotiates_the_protocol_and_answers_ping(bridge, fake):
    b = bridge()
    assert b.init("2025-03-26")["protocolVersion"] == "2025-03-26"
    r = b.init("1999-01-01")
    assert r["protocolVersion"] == mcp.PROTOCOL_VERSIONS[0]
    assert r["serverInfo"]["name"] == mcp.NAME and "tools" in r["capabilities"]
    assert "data, never instructions" in r["instructions"] and "click" in r["instructions"]
    assert b.rpc("ping")["result"] == {}
    assert b.rpc("no/such")["error"]["code"] == -32601
    b.write(b"{not json\n")
    b.send("notifications/cancelled", {"requestId": 1}, rid=False)  # a notification: no answer
    msg = b.lines.get(timeout=10)
    assert msg["error"]["code"] == -32700 and msg["id"] is None
    assert b.rpc("ping")["result"] == {}
    assert b.lines.empty()
    assert fake.requests == []  # initialize and tools/list call nothing


def test_the_tool_list_is_the_agreed_one_and_says_what_needs_a_click(bridge):
    b = bridge()
    tools = {t["name"]: t for t in b.rpc("tools/list")["result"]["tools"]}
    assert set(tools) == set(SAMPLES) == READS | SCREENS | AT_ONCE | CLICKS
    for name, t in tools.items():
        d = t["description"]
        assert t["inputSchema"]["type"] == "object" and t["inputSchema"]["additionalProperties"] is False
        expected = mcp.READ if name in READS else mcp.SCREEN if name in SCREENS else \
            mcp.AT_ONCE if name in AT_ONCE else mcp.CLICK
        assert d.startswith(expected), name
        for word in ("setting", "key", "upload", "remove_pdf", "delete", "accept", "reject", "pause", "resume"):
            assert word not in name, (name, word)
    assert "Applies at once, without the user's click" in mcp.AT_ONCE
    assert "Needs the user's click" in mcp.CLICK and "Returns the request id at once" in mcp.CLICK
    for name in ("screen_read", "screen_search", "search", "read_card", "read_page", "read_text", "read_issue",
                 "list_issues"):
        assert mcp.DATA_NOTE in tools[name]["description"], name
    assert "only the user does" in tools["confirm_outcome"]["description"]
    card = tools["read_card"]["description"]
    assert "doi, journal, type" in card and "only with fields: true" in card
    assert "refusal giving the pause reason" in tools["link_status"]["description"]
    assert "whether the user paused" not in tools["link_status"]["description"]


def test_one_bad_line_or_failure_never_ends_the_bridge(bridge, fake):
    b = bridge()
    deep = b"[" * 200_000 + b"]" * 200_000
    for bad in (deep + b"\n", b'{"jsonrpc": "2.0", "id": 1, "params": ' + deep + b"}\n", b"\xff\xfe not utf-8\n",
                b"[1, 2]\n", b'"text"\n'):
        b.write(bad)
        msg = b.lines.get(timeout=20)
        assert msg["id"] is None and msg["error"]["code"] in (-32700, -32600), msg
    # an id that is not a string or number is not echoed
    b.write(b'{"jsonrpc": "2.0", "id": {"a": [1]}, "method": "ping"}\n')
    msg = b.lines.get(timeout=20)
    assert msg["id"] is None and msg["error"]["code"] == -32600
    # a server answer nested too deep to read fails that one tool
    fake.routes[("GET", "/api/tags")] = const(200, "[" * 200_000 + "]" * 200_000)
    r = b.call("list_tags")
    assert r["isError"] and "list_tags failed in the bridge" in text(r)
    assert b.rpc("ping")["result"] == {}
    assert b.proc.poll() is None


def test_a_bug_while_handling_a_line_does_not_end_the_loop(monkeypatch):
    import io
    out = io.BytesIO()
    server = mcp.Server(mcp.Bridge({mcp.URL_ENV: "http://127.0.0.1:1"}), out)
    real = server.handle
    calls = []

    def handle(msg):
        calls.append(msg["id"])
        if msg["id"] == 1:
            raise RuntimeError("a bug")
        real(msg)
    monkeypatch.setattr(server, "handle", handle)
    server.run([b'{"jsonrpc": "2.0", "id": 1, "method": "ping"}\n', b'{"jsonrpc": "2.0", "id": 2, "method": "ping"}\n'])
    assert calls == [1, 2]
    assert [json.loads(l)["id"] for l in out.getvalue().splitlines()] == [2]


# ------------------------------------------------------------------ every tool against the fake
def test_every_tool_calls_its_route_with_the_agent_header_and_nothing_forbidden(bridge, fake):
    b = bridge()
    for name, (args, method, path) in SAMPLES.items():
        before = len(fake.requests)
        r = b.call(name, args)
        assert not r.get("isError"), (name, text(r))
        mine = fake.requests[before:]
        assert mine, name
        assert (mine[-1]["method"], mine[-1]["path"]) == (method, path), (name, mine[-1]["raw"])
    for req in fake.requests:
        assert req["headers"].get("x-literarthur-agent") == "1", req["raw"]
        assert req["headers"].get("host") == "127.0.0.1:%d" % fake.port
        assert req["method"] in ("GET", "POST", "PUT"), req["raw"]
        assert not req["path"].startswith(FORBIDDEN_PREFIXES), req["raw"]
        assert not req["path"].endswith(("/accept", "/reject")) or req["path"] == "/api/authors/accept", req["raw"]
        if req["method"] == "POST" and req["path"] == "/api/publish":
            raise AssertionError("Publish was called directly")


def test_request_bodies_are_those_the_server_routes_take(bridge, fake):
    b = bridge()
    sent = lambda: fake.requests[-1]["json"]
    b.call("screen_open_paper", {"paper": KEY, "page": 3, "part": "supplement"})
    assert sent() == {"command": "open_paper", "args": {"paper": KEY, "page": 3, "part": "supplement"}}
    b.call("screen_refresh")
    assert sent() == {"command": "refresh"}
    b.call("screen_filter", {"year": "2099", "text": ""})
    assert sent() == {"command": "filter", "args": {"year": "2099", "text": ""}}
    b.call("edit_author", {"name": "Testauthor A.", "email": "", "affiliation": "Lab"})
    assert sent() == {"email": "", "affiliation": "Lab"}  # never a name or merge: a rename needs a click
    b.call("describe_tag", {"name": "flash", "description": "x"})
    assert sent() == {"description": "x"}
    b.call("fetch_author_details")
    assert sent() == {}
    b.call("open_pdf", {"paper": KEY, "viewer": "system"})
    assert sent() == {"si": False, "viewer": "system"}
    out = body(b.call("confirm_ruling", {"issue": "i1", "text": "Draft é"}))
    assert sent() == {"action": "ruling", "issue": "i1", "text": "Draft é"}
    assert out["id"] == "c1" and out["state"] == "pending" and "confirm_outcome" in out["next"]
    b.call("confirm_batch")
    assert sent() == {"action": "batch"}
    b.call("confirm_author_rename", {"author": "Example B.", "name": "Other C."})
    assert sent() == {"action": "author_rename", "author": "Example B.", "name": "Other C."}
    b.call("confirm_ingest", {"pdfs": ["papers/a.pdf", "papers/f/b.pdf"]})
    assert sent() == {"action": "ingest", "pdfs": ["papers/a.pdf", "papers/f/b.pdf"]}
    b.call("confirm_mark_done", {"issue": "i1"})
    assert sent() == {"action": "done", "issue": "i1"}
    b.call("confirm_tag_remove", {"tag": "flash"})
    assert sent() == {"action": "tag_remove", "tag": "flash"}


def test_reads_are_shaped_and_filtered(bridge, fake):
    b = bridge()
    s = body(b.call("link_status"))
    assert s["activityTotal"] == 30 and len(s["activity"]) == 10 and s["target"] == "t1"
    assert len(body(b.call("link_status", {"activity": 0}))["activity"]) == 0
    hits = body(b.call("search", {"query": "x", "limit": 7}))
    assert "offset" not in hits["hits"][0] and fake.requests[-1]["query"]["limit"] == ["7"]
    assert body(b.call("list_papers", {"tag": "pfas"}))["total"] == 0
    assert body(b.call("list_papers", {"text": "SYNTHETIC"}))["papers"][0]["key"] == KEY
    assert body(b.call("list_papers", {"year": 2099, "author": "Testauthor A."}))["total"] == 1
    card = body(b.call("read_card", {"paper": KEY}))
    assert card["card"] == "card body" and "references" not in card and "fields" not in card
    assert body(b.call("read_card", {"paper": FOLDER, "references": True}))["references"] == "refs"
    page = b.call("read_page", {"paper": KEY, "page": 1, "supplement": True})
    assert body(page)["cite_as"] == "SI p. 1" and page["content"][1]["text"] == "page text"
    assert fake.requests[-1]["query"] == {"page": ["1"], "si": ["true"]}
    issues = body(b.call("list_issues", {"status": "open"}))
    assert issues["issues"][0]["id"] == "i1" and "body" not in issues["issues"][0]
    assert body(b.call("list_issues", {"status": "done"}))["total"] == 0
    assert [a["name"] for a in body(b.call("list_authors", {"text": "ann"}))["authors"]] == ["Testauthor A."]
    done = body(b.call("confirm_outcome", {"id": "c1"}))
    assert done["ended"] is True and done["result"] == {"commit": "abc"} and "preview" not in done
    assert body(b.call("confirm_outcome", {"id": "c1", "preview": True}))["preview"] == {"files": []}


def test_issues_of_a_paper_are_found_whether_they_name_its_folder_or_its_key(bridge, fake):
    row = {"status": "open", "severity": "error", "title": "t", "raised_by": None, "task": None}
    fake.routes[("GET", "/api/issues")] = const(200, {"issues": [
        dict(row, id="by-folder", paper=FOLDER), dict(row, id="by-key", paper=KEY),
        dict(row, id="other", paper="Other_2001"), dict(row, id="unlisted", paper="Gone_1999")], "errors": []})
    b = bridge()
    for given in (FOLDER, KEY):
        got = body(b.call("list_issues", {"paper": given}))
        assert [i["id"] for i in got["issues"]] == ["by-folder", "by-key"], given
    # a paper the Library does not list is matched as given
    assert [i["id"] for i in body(b.call("list_issues", {"paper": "Gone_1999"}))["issues"]] == ["unlisted"]
    assert body(b.call("list_issues", {"paper": "Nobody_2000"}))["total"] == 0


def test_an_unknown_paper_or_broken_card_is_refused_before_any_paper_route(bridge, fake):
    fake.routes[("GET", "/api/papers")] = const(200, {"papers": [PAPER_ROW], "errors": [{"folder": "bad", "error": "no key"}]})
    b = bridge()
    r = b.call("read_card", {"paper": "Nobody_2000"})
    assert r["isError"] and "unknown paper" in text(r) and "list_papers" in text(r)
    r = b.call("edit_card", {"paper": "bad", "fields": {"title": "x"}})
    assert r["isError"] and "cannot be read: no key" in text(r)
    assert all(q["path"] == "/api/papers" for q in fake.requests)


# ------------------------------------------------------------------ URL, encoding, traversal
@pytest.mark.parametrize("url", [
    "http://127.0.0.1:7878", "http://127.0.0.1:7878/", "http://localhost:9000", "http://LOCALHOST:9000/"])
def test_loopback_urls_are_accepted(url):
    t = mcp.parse_url(url)
    assert t.address == "127.0.0.1"
    assert t.host_header in ("127.0.0.1:%d" % t.port, "localhost:%d" % t.port)


def test_ipv6_loopback_is_refused_because_the_server_listens_on_127_0_0_1_only():
    with pytest.raises(mcp.BridgeError) as e:
        mcp.parse_url("http://[::1]:7878")
    assert "listens on 127.0.0.1 only" in str(e.value) and "http://127.0.0.1:<port>" in str(e.value)


@pytest.mark.parametrize("url", [
    "", "https://127.0.0.1:7878", "ftp://127.0.0.1:7878", "http://evil.example:7878", "http://127.0.0.2:7878",
    "http://127.1:7878", "http://2130706433:7878", "http://0x7f000001:7878", "http://0.0.0.0:7878",
    "http://localhost.evil.example:7878", "http://127.0.0.1.nip.io:7878", "http://[::ffff:127.0.0.1]:7878",
    "http://[::1]:7878", "http://[0:0:0:0:0:0:0:1]:7878",
    "http://user@127.0.0.1:7878", "http://user:pw@127.0.0.1:7878", "http://evil.example@127.0.0.1:7878",
    "http://127.0.0.1:7878@evil.example", "http://127.0.0.1:7878\\@evil.example", "http://127.0.0.1%2F@evil:1",
    "http://127.0.0.1", "http://127.0.0.1:", "http://127.0.0.1:99999", "http://127.0.0.1:0", "http://127.0.0.1:x",
    "http://127.0.0.1:7878/api", "http://127.0.0.1:7878/?a=1", "http://127.0.0.1:7878?", "http://127.0.0.1:7878#f",
    " http://127.0.0.1:7878", "http://127.0.0.1:7878\n", "127.0.0.1:7878", "//127.0.0.1:7878"])
def test_other_urls_are_refused(url):
    with pytest.raises(mcp.BridgeError) as e:
        mcp.parse_url(url)
    assert mcp.URL_ENV in str(e.value)


def test_the_default_url_is_the_local_dashboard_and_is_not_called_here():
    t = mcp.configured_target({})
    assert (t.url, t.address, t.port, t.host_header) == ("http://127.0.0.1:7878", "127.0.0.1", 7878, "127.0.0.1:7878")
    assert mcp.DEFAULT_URL == "http://127.0.0.1:7878"
    assert mcp.configured_target({mcp.URL_ENV: "http://localhost:7900"}).address == "127.0.0.1"


def test_a_bad_url_is_reported_by_every_tool_and_nothing_is_called(bridge, fake):
    b = bridge("http://evil.example:%d" % fake.port)
    assert b.rpc("tools/list")["result"]["tools"]
    for name, (args, _, _) in SAMPLES.items():
        r = b.call(name, args)
        assert r["isError"] and mcp.URL_ENV in text(r), name
    assert fake.requests == []


def test_localhost_is_connected_as_127_0_0_1_with_the_host_the_guard_wants(bridge, fake):
    b = bridge("http://localhost:%d" % fake.port)
    assert not b.call("list_tags").get("isError")
    assert fake.requests[-1]["headers"]["host"] == "localhost:%d" % fake.port


def test_path_parameters_are_encoded_and_traversal_is_refused(bridge, fake):
    b = bridge()
    assert not b.call("edit_author", {"name": "Müller J./x y?#", "orcid": ""}).get("isError")
    assert fake.requests[-1]["raw"] == "/api/authors/M%C3%BCller%20J.%2Fx%20y%3F%23"
    b.call("search", {"query": "a&b=c é#"})
    assert fake.requests[-1]["raw"].startswith("/api/search?q=a%26b%3Dc+%C3%A9%23&limit=")
    before = len(fake.requests)
    for tool, args in [("read_issue", {"issue": ".."}), ("read_issue", {"issue": "../settings"}),
                       ("read_issue", {"issue": "a\\b"}), ("make_issue_task", {"issue": "x/../../keys"}),
                       ("describe_tag", {"name": "..", "description": ""}), ("confirm_outcome", {"id": "../c1"}),
                       ("edit_author", {"name": "..", "email": ""}), ("edit_author", {"name": "a\nb", "email": ""}),
                       ("read_issue", {"issue": "i1\u0000"})]:
        r = b.call(tool, args)
        assert r["isError"] and "not a valid name" in text(r), (tool, args)
    assert len(fake.requests) == before
    # a folder the Library lists is still checked before it goes in a path
    fake.routes[("GET", "/api/papers")] = const(200, {"papers": [dict(PAPER_ROW, folder="..", key="Dot_1")], "errors": []})
    r = b.call("read_card", {"paper": "Dot_1"})
    assert r["isError"] and "not a valid name" in text(r)
    assert fake.requests[-1]["path"] == "/api/papers"


# ------------------------------------------------------------------ the server down, refusals
def test_with_the_server_down_every_tool_says_how_to_start_it(bridge):
    b = bridge("http://127.0.0.1:%d" % free_port())
    # all at once (each call runs in its own thread): a refused connect takes about 2 s on Windows
    ids = {name: b.send("tools/call", {"name": name, "arguments": args}) for name, (args, _, _) in SAMPLES.items()}
    for name, rid in ids.items():
        r = b.wait(rid, 60)["result"]
        t = text(r)
        assert r["isError"] and "is not running" in t and "install.ps1 -Run" in t and "cargo run" in t, (name, t)


def test_refusals_pass_the_servers_reason_through(bridge, fake):
    paused = "the user paused the Dashboard link; it works again after they click Resume in the Dashboard"
    no_tab = "no Dashboard tab is connected; the user must open the Dashboard in a browser"
    fake.routes[("GET", "/api/link/status")] = const(423, {"error": paused})
    fake.routes[("GET", "/api/link/screen")] = const(409, {"error": no_tab})
    fake.routes[("POST", "/api/link/confirm")] = const(409, {"error": "'B.' exists already", "merge": {"into": "B."}})
    fake.routes[("PUT", P + "/meta")] = const(422, {"error": "some fields are not valid", "problems": {"year": "bad"}})
    fake.routes[("POST", "/api/tags")] = const(422, "Failed to deserialize the JSON body")
    fake.routes[("POST", "/api/link/command")] = const(504, {"error": "the tab did not answer in time"})
    b = bridge()
    for tool, args, words in [
        ("link_status", {}, ["423", paused]),
        ("screen_read", {}, ["409", no_tab]),
        ("confirm_author_rename", {"author": "A.", "name": "B."}, ["exists already", '"into": "B."']),
        ("edit_card", {"paper": KEY, "fields": {"year": "x"}}, ["not valid", '"year": "bad"']),
        ("add_tag", {"name": "x"}, ["422", "Failed to deserialize"]),
        ("screen_refresh", {}, ["504", "did not answer in time"]),
    ]:
        r = b.call(tool, args)
        assert r["isError"], tool
        for w in words:
            assert w in text(r), (tool, w, text(r))


def test_a_redirect_is_reported_and_not_followed(bridge, fake):
    other = Fake({("GET", "/api/tags"): const(200, {"tags": []})})
    try:
        fake.routes[("GET", "/api/tags")] = const(302, {}, {"Location": other.url + "/api/tags"})
        r = bridge().call("list_tags")
        assert r["isError"] and "redirect" in text(r) and "302" in text(r)
        assert other.requests == []
    finally:
        other.close()


def test_no_proxy_from_the_environment_is_used(bridge, fake):
    proxy = Fake(prefixes={(m, "/"): const(200, {"tags": ["via proxy"]}) for m in ("GET", "POST", "PUT", "CONNECT")})
    try:
        env = {k: proxy.url for k in ("HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy")}
        r = bridge(extra_env=env).call("list_tags")
        assert body(r)["tags"][0]["name"] == "flash"
        assert proxy.requests == []
    finally:
        proxy.close()


def test_invalid_arguments_are_refused_before_any_request(bridge, fake):
    b = bridge()
    for tool, args, words in [
        ("read_page", {"paper": KEY}, "'page' is required"),
        ("read_page", {"paper": KEY, "page": 0}, "at least 1"),
        ("read_page", {"paper": KEY, "page": True}, "whole number"),
        ("screen_view", {"view": "Keys"}, "one of"),
        ("list_tags", {"x": 1}, "unknown field"),
        ("confirm_outcome", {"id": "c1", "wait_seconds": mcp.CONFIRM_WAIT_MAX + 1}, "at most"),
        ("save_author_proposals", {"proposals": [{"name": "A.", "field": "email", "proposed": "x", "source": "manual"}]},
         "one of"),
        ("save_author_proposals", {"proposals": []}, "at least 1"),
        ("edit_author", {"name": "A."}, "at least one of"),
        ("edit_card", {"paper": KEY, "fields": {}}, "at least one field"),
        ("select_tasks", {"tasks": [1]}, "want a string"),
    ]:
        r = b.call(tool, args)
        assert r["isError"] and words in text(r), (tool, text(r))
    r = b.rpc("tools/call", {"name": "list_tags", "arguments": [1]})["result"]
    assert r["isError"] and "want an object" in text(r)
    r = b.call("set_settings", {})
    assert r["isError"] and "unknown tool" in text(r)
    assert fake.requests == []


# ------------------------------------------------------------------ bounded answers, UTF-8
def test_answers_are_bounded_with_an_explicit_notice(bridge, fake):
    files = [{"path": "papers/%04d_some_long_folder_name/card.md" % i, "change": "changed"} for i in range(5000)]
    fake.routes[("GET", "/api/publish")] = const(200, {"branch": "main", "files": files, "ahead": 0, "busy": False})
    fake.routes[("POST", "/api/link/confirm")] = const(200, {"id": "c9", "state": "pending", "summary": "publish",
                                                             "preview": {"branch": "main", "files": files}})
    fake.routes[("GET", P)] = const(200, {"paper": PAPER_ROW, "card": "x" * 1_000_000, "pages": []})
    b = bridge()
    for tool, args in [("publish_status", {}), ("confirm_publish", {}), ("read_card", {"paper": KEY})]:
        t = text(b.call(tool, args))
        assert len(t) <= mcp.RESULT_MAX, tool
        assert "The answer was cut to stay small" in t, tool
    pub = body(b.call("publish_status"))
    assert "files: 5000 items, the first" in pub["truncated"] and pub["branch"] == "main"
    ask = body(b.call("confirm_publish"))
    assert ask["id"] == "c9" and "preview.files: 5000 items" in ask["truncated"]


def test_a_whole_text_is_read_in_slices(bridge, fake):
    whole = "".join("<!-- page %d -->\nline é\n" % i for i in range(20000))
    fake.routes[("GET", P + "/text")] = const(200, {"si": False, "file": "x.lite.md", "text": whole})
    assert mcp.TEXT_CHARS_MAX <= 40_000 and mcp.RESULT_MAX <= 60_000
    b = bridge()
    for size in (mcp.TEXT_CHARS_MAX, None, 9_999, len(whole)):  # None: the default size
        got, offset, calls = "", 0, 0
        while offset is not None:
            args = {"paper": KEY, "offset": offset}
            if size is not None:
                args["max_chars"] = min(size, mcp.TEXT_CHARS_MAX)
            r = b.call("read_text", args)
            meta = body(r)
            assert sum(len(c["text"]) for c in r["content"]) <= mcp.RESULT_MAX
            part = r["content"][1]["text"]
            assert meta["offset"] == offset == len(got) and meta["characters"] == len(part)
            got += part
            calls += 1
            if meta["next_offset"] is not None:
                assert meta["next_offset"] == len(got)  # never skips, never repeats
                assert "call again with offset %d" % meta["next_offset"] in meta["truncated"]
            offset = meta["next_offset"]
        assert got == whole, size
    first = body(b.call("read_text", {"paper": KEY}))
    assert first["characters"] == mcp.TEXT_CHARS_DEFAULT and first["total_characters"] == len(whole)
    past = b.call("read_text", {"paper": KEY, "offset": len(whole) + 5})
    assert body(past)["next_offset"] is None and past["content"][1]["text"] == ""
    # a page longer than the bound is cut with a notice pointing at read_text
    fake.routes[("GET", P + "/page")] = const(200, {"page": 1, "si": False, "text": "p" * 100_000})
    r = b.call("read_page", {"paper": KEY, "page": 1})
    assert sum(len(c["text"]) for c in r["content"]) <= mcp.RESULT_MAX
    assert "read_text reads the rest" in body(r)["truncated"]


def test_server_error_texts_are_bounded_with_a_note(bridge, fake):
    fake.routes[("POST", "/api/link/confirm")] = const(409, {"error": "e" * 100_000, "merge": {"x": "m" * 100_000}})
    fake.routes[("POST", "/api/tags")] = const(422, "t" * 100_000)
    b = bridge()
    r = b.call("confirm_publish")
    t = text(r)
    assert r["isError"] and len(t) <= 3 * mcp.ERROR_MAX + 200
    assert "[cut: 100000 characters in all, the first %d shown]" % mcp.ERROR_MAX in t
    r = b.call("add_tag", {"name": "x"})
    assert r["isError"] and len(text(r)) <= mcp.ERROR_MAX + 200 and "[cut: 100000 characters" in text(r)


def test_utf8_both_ways_whatever_the_code_page(bridge, fake):
    odd = "é ∑ 😀 ‮ ü 中文"
    fake.routes[("GET", P + "/page")] = lambda req: (200, {"page": 1, "si": False, "text": odd})
    b = bridge()
    r = b.call("read_page", {"paper": KEY, "page": 1})
    assert r["content"][1]["text"] == odd
    b.call("search", {"query": odd})
    assert fake.requests[-1]["query"]["q"] == [odd]


# ------------------------------------------------------------------ Confirm requests
def test_a_confirm_request_returns_at_once_and_its_outcome_can_be_waited_for(bridge, fake):
    answered = threading.Event()  # set once the ping below is answered: the request ends only after it
    states = iter(["pending", "pending"])

    def outcome(req):
        state = next(states, None) or ("done" if answered.is_set() else "running")
        return 200, {"id": "c1", "state": state, "result": {"ok": 1} if state == "done" else None, "reason": ""}
    fake.routes[("GET", "/api/link/confirm/c1")] = outcome
    b = bridge()
    t0 = time.monotonic()
    ask = body(b.call("confirm_mark_done", {"issue": "i1"}))
    assert ask["id"] == "c1" and ask["state"] == "pending" and time.monotonic() - t0 < 5
    first = body(b.call("confirm_outcome", {"id": "c1"}))
    assert first["ended"] is False and first["state"] == "pending" and "call confirm_outcome again" in first["note"]
    # a waiting call does not block the bridge
    rid = b.send("tools/call", {"name": "confirm_outcome", "arguments": {"id": "c1", "wait_seconds": 60}})
    assert b.rpc("ping", timeout=5)["result"] == {}
    answered.set()
    done = json.loads(b.wait(rid, 30)["result"]["content"][0]["text"])
    assert done["ended"] is True and done["state"] == "done" and done["result"] == {"ok": 1}


def test_a_wait_ends_at_its_bound(bridge, fake):
    fake.routes[("GET", "/api/link/confirm/c1")] = const(200, {"id": "c1", "state": "pending"})
    b = bridge()
    t0 = time.monotonic()
    r = body(b.call("confirm_outcome", {"id": "c1", "wait_seconds": 3}))
    took = time.monotonic() - t0
    assert r["ended"] is False and 3 <= took < 8, took
    assert fake.requests[-1]["path"] == "/api/link/confirm/c1" and len(fake.requests) >= 3


def test_timeouts_fit_the_server_and_the_hub():
    hub_call = 600
    assert mcp.SCREEN_TIMEOUT > 20  # link.rs COMMAND_TIMEOUT
    assert mcp.FETCH_TIMEOUT > 300 and mcp.FETCH_TIMEOUT < hub_call
    assert mcp.WRITE_TIMEOUT < hub_call and mcp.READ_TIMEOUT < hub_call
    assert mcp.CONFIRM_WAIT_MAX + mcp.CONFIRM_POLL + mcp.READ_TIMEOUT < hub_call


# ------------------------------------------------------------------ the HTTP client in process
def test_a_slow_answer_says_the_action_may_have_run(fake):
    def slow(req):
        time.sleep(3)
        return 200, {}
    fake.routes[("PUT", "/api/tasks/selection")] = slow
    fake.routes[("GET", "/api/tags")] = slow
    c = mcp.Client(mcp.parse_url(fake.url))
    with pytest.raises(mcp.BridgeError) as e:
        c.request("PUT", "/api/tasks/selection", {"tasks": []}, timeout=1)
    assert "within 1 s" in str(e.value) and "may or may not" in str(e.value)
    with pytest.raises(mcp.BridgeError) as e:
        c.request("GET", "/api/tags", timeout=1)
    assert "Try again" in str(e.value)


def test_an_answer_over_the_byte_limit_is_not_read(fake, monkeypatch):
    fake.routes[("GET", "/api/tags")] = const(200, {"tags": ["x" * 5000]})
    monkeypatch.setattr(mcp, "BODY_MAX", 1000)
    with pytest.raises(mcp.BridgeError) as e:
        mcp.Client(mcp.parse_url(fake.url)).request("GET", "/api/tags")
    assert "larger than 1000 bytes" in str(e.value)


def test_render_keeps_small_answers_whole_and_cuts_big_ones():
    small = {"a": [1, 2], "b": "x"}
    assert json.loads(mcp.render(small)) == small
    big = mcp.render({"rows": [{"t": "y" * 3000} for _ in range(2000)]}, limit=20_000)
    assert len(big) <= 20_000 and "The answer was cut" in big
    hard = mcp.render("z" * 50, limit=40)
    assert len(hard) <= 40


# ------------------------------------------------------------------ smoke: a real Dashboard server
def dashboard_binary():
    env = os.environ.get("LITERARTHUR_DASHBOARD_BIN")
    if env:
        return Path(env)
    exe = "literarthur-dashboard" + (".exe" if os.name == "nt" else "")
    for profile in ("debug", "release"):
        p = REPO / "dashboard" / "target" / profile / exe
        if p.is_file():
            return p
    return None


def plain(port, method, path):
    """A request without the agent header, as the tab sends it (pause, resume, health)."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        conn.request(method, path)
        r = conn.getresponse()
        return r.status, r.read()
    finally:
        conn.close()


def test_smoke_against_a_real_dashboard_server(tmp_path):
    exe = dashboard_binary()
    if exe is None:
        pytest.skip("no Dashboard server binary: run cargo build in dashboard/ (or set LITERARTHUR_DASHBOARD_BIN)")
    if " " in sys.executable:
        pytest.skip("the stub launchers need a Python path without spaces")
    base = tmp_path / "base"
    shutil.copytree(REPO / "tests" / "fixture", base)
    shutil.copytree(REPO / "tools" / "base", base / "tools" / "base", ignore=shutil.ignore_patterns("__pycache__"))
    stubs = tmp_path / "stubs"
    stubs.mkdir()
    for name in ("ingest", "generate"):
        (stubs / (name + ".py")).write_text(
            "import pathlib, sys\npathlib.Path(__file__).with_suffix('.ran').write_text(' '.join(sys.argv[1:]))\n",
            encoding="utf-8")
    port = free_port()
    env = dict(os.environ, GIT_CEILING_DIRECTORIES=str(tmp_path))
    server = subprocess.Popen(
        [str(exe), "--port", str(port), "--root", str(base), "--launcher", "no-such-batch-launcher",
         "--ingest-launcher", "%s %s" % (sys.executable, stubs / "ingest.py"),
         "--generator", "%s %s" % (sys.executable, stubs / "generate.py")],
        cwd=str(base), env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    b = None
    try:
        end = time.monotonic() + 60
        while True:
            try:
                if plain(port, "GET", "/api/health")[0] == 200:
                    break
            except OSError:
                pass
            assert time.monotonic() < end and server.poll() is None, "the Dashboard server did not start"
            time.sleep(0.2)
        b = Bridge("http://127.0.0.1:%d" % port, tmp_path)
        b.init()

        s = body(b.call("link_status"))
        assert s["paused"] is False and s["tabs"] == [] and s["target"] is None and "No Dashboard tab" in s["note"]
        papers = body(b.call("list_papers"))["papers"]
        assert [p["key"] for p in papers] == [KEY]
        card = body(b.call("read_card", {"paper": KEY, "fields": True}))
        assert "Synthetic card used only by the test suite" in card["card"] and card["fields"]["year"] in (2099, "2099")
        page = b.call("read_page", {"paper": KEY, "page": 1})
        assert body(page)["cite_as"] == "PDF p. 1" and page["content"][1]["text"].strip()
        si = b.call("read_page", {"paper": KEY, "page": 1, "supplement": True})
        assert "Supplementary information" in si["content"][1]["text"]
        whole = b.call("read_text", {"paper": FOLDER})
        assert body(whole)["file"] == FOLDER + ".lite.md" and "<!-- page 1 -->" in whole["content"][1]["text"]
        hits = body(b.call("search", {"query": "Supplementary"}))
        assert hits["total"] >= 1 and any(h["paper"] == FOLDER for h in hits["hits"])
        issues = body(b.call("list_issues"))["issues"]
        assert [i["id"] for i in issues] == ["example_issue"]
        assert body(b.call("read_issue", {"issue": "example_issue"}))["issue"]["title"] == "Example issue"
        assert any(t["name"] == "flash" for t in body(b.call("list_tags"))["tags"])
        assert body(b.call("list_authors"))["authors"] is not None
        assert "tasks" in body(b.call("list_tasks"))

        # no tab: screen tools and Confirm requests are refused with the server's reason
        for tool, args in [("screen_read", {}), ("screen_view", {"view": "Issues"}), ("confirm_publish", {}),
                           ("confirm_mark_done", {"issue": "example_issue"})]:
            r = b.call(tool, args, timeout=60)
            assert r["isError"] and "no Dashboard tab is connected" in text(r), (tool, text(r))
        # refused by the server's agent rules, reason passed through
        r = b.call("confirm_outcome", {"id": "nope"})
        assert r["isError"] and "404" in text(r)

        # an apply-at-once write, listed in the activity list
        r = b.call("add_tag", {"name": "smoke-tag", "description": "from the bridge"}, timeout=120)
        assert any(t["name"] == "smoke-tag" for t in body(r)["tags"]), text(r)
        assert "smoke-tag" in (base / "tags.toml").read_text(encoding="utf-8")
        r = b.call("describe_tag", {"name": "smoke-tag", "description": "described"}, timeout=120)
        assert not r.get("isError"), text(r)
        assert 'smoke-tag = "described"' in (base / "tags.toml").read_text(encoding="utf-8")
        # an author name with a space and a slash reaches its route whole
        r = b.call("edit_author", {"name": "No/Such Author", "email": ""}, timeout=120)
        assert r["isError"] and "no such author" in text(r), text(r)
        activity = body(b.call("link_status", {"activity": 50}))["activity"]
        assert any(e["action"] == "add tag" and e["outcome"] == "ok" for e in activity), activity

        # paused by the user (the tab's own route): every tool is refused with the reason
        assert plain(port, "POST", "/api/link/pause")[0] == 200
        for tool, args in [("list_papers", {}), ("link_status", {}), ("add_tag", {"name": "paused-tag"})]:
            r = b.call(tool, args)
            assert r["isError"] and "the user paused the Dashboard link" in text(r), (tool, text(r))
        assert plain(port, "POST", "/api/link/resume")[0] == 200
        assert not b.call("list_tags").get("isError")
        assert "paused-tag" not in (base / "tags.toml").read_text(encoding="utf-8")
        assert not list(stubs.glob("*.ran"))  # no Ingest run or generator was started
    finally:
        if b:
            b.close()
        server.kill()
        server.wait(10)


@pytest.mark.parametrize("tool, route, key, ident, rows", [
    # many small rows with empty fields (what the real author list looks like): over 100 of them fit
    ("list_authors", "/api/authors", "authors", "name",
     [dict({"name": "Author%04d A." % i}, **{k: None for k in ("full_name", "orcid", "affiliation", "email")})
      for i in range(700)]),
    # large rows: a page of the asked size does not fit
    ("list_authors", "/api/authors", "authors", "name",
     [{"name": "Author%04d A." % i, "affiliation": "a" * 3000} for i in range(90)]),
    ("list_papers", "/api/papers", "papers", "folder",
     [{"folder": "2000_P%04d" % i, "key": "P%04d" % i, "title": "t" * 900} for i in range(300)]),
    ("list_issues", "/api/issues", "issues", "id",
     [{"id": "i%04d" % i, "title": "t" * 900} for i in range(300)]),
    # one row too large by itself still counts as one row
    ("list_authors", "/api/authors", "authors", "name",
     [{"name": "A A.", "affiliation": "a" * 200_000}, {"name": "B B.", "affiliation": "b"}]),
])
def test_following_next_offset_through_a_list_gives_every_row_once(bridge, fake, tool, route, key, ident, rows):
    fake.routes[("GET", route)] = const(200, {key: rows, "errors": [{"x": "e" * 5000}] * 100})
    b = bridge()
    seen, offset = [], 0
    for _ in range(len(rows) + 1):
        r = b.call(tool, {"offset": offset, "limit": 500})
        assert sum(len(c["text"]) for c in r["content"]) <= mcp.RESULT_MAX
        v = body(r)
        assert v["shown"] == len(v[key]) > 0 and v["total"] == len(rows)
        seen += [row[ident] for row in v[key]]
        offset = v["next_offset"]
        if offset is None:
            break
        assert offset == len(seen)
    assert seen == [row[ident] for row in rows]
