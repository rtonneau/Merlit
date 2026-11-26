"""openalex.py test: the OpenAlex connection test, with a fake opener (never the network or the real keyring)."""
import email.message
import importlib.util
import io
import json
import urllib.error
from pathlib import Path

TOOLS = Path(__file__).resolve().parent.parent / "tools" / "base"
KEY = "s3cret-OA-key"


def load_module(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


oa = load_module("openalex")


class Response(io.BytesIO):
    def __init__(self, body, headers=None, status=200):
        super().__init__(json.dumps(body).encode())
        self.status = status
        self.headers = email.message.Message()
        for k, v in (headers or {}).items():
            self.headers[k] = v


def opener_of(answer, seen):
    def opener(request, timeout):
        seen.append(request.full_url)
        if isinstance(answer, Exception):
            raise answer
        return answer
    return opener


def http_error(code, reason="Unauthorized"):
    return urllib.error.HTTPError("https://api.openalex.org/x", code, reason, email.message.Message(), io.BytesIO(b"{}"))


RATE = {"api_key": "s3c...key", "rate_limit": {"daily_budget_usd": 1, "daily_used_usd": 0.0001,
                                               "daily_remaining_usd": 0.9999, "resets_at": "2026-11-27T00:00:00.000Z"}}


def test_a_set_key_asks_the_rate_limit_endpoint_and_reports_the_budget():
    seen = []
    r = oa.test(KEY, "keyring", opener=opener_of(Response(RATE), seen))
    assert seen == [f"https://api.openalex.org/rate-limit?api_key={KEY}"]
    assert (r["ok"], r["state"], r["status"], r["key_set"], r["key_source"]) == (True, "accepted", 200, True, "keyring")
    assert (r["budget_usd"], r["remaining_usd"], r["resets_at"]) == (1.0, 0.9999, "2026-11-27T00:00:00.000Z")
    assert r["message"] == ("OpenAlex accepted the API key (OS keyring): USD 0.9999 of USD 1 left today, "
                            "resets 2026-11-27T00:00:00.000Z")
    assert KEY not in json.dumps(r)


def test_a_key_from_the_environment_is_named_as_such():
    r = oa.test(KEY, "env", opener=opener_of(Response(RATE), []))
    assert "(env var OPENALEX_API_KEY)" in r["message"]


def test_a_rejected_key_is_reported_without_the_key():
    r = oa.test(KEY, "keyring", opener=opener_of(http_error(401), []))
    assert (r["ok"], r["state"], r["status"]) == (False, "rejected", 401)
    assert "rejected the API key" in r["message"] and KEY not in json.dumps(r)


def test_no_key_asks_works_unauthenticated_and_reports_the_shared_budget():
    seen = []
    headers = {"X-RateLimit-Limit-USD": "0.1", "X-RateLimit-Remaining-USD": "0.0999"}
    r = oa.test("", None, opener=opener_of(Response({"meta": {}, "results": []}, headers), seen))
    assert seen == ["https://api.openalex.org/works?per-page=1&select=id"]
    assert (r["ok"], r["state"], r["key_set"], r["key_source"]) == (False, "no_key", False, None)
    assert (r["budget_usd"], r["remaining_usd"]) == (0.1, 0.0999)
    assert "No OpenAlex API key set" in r["message"] and "USD 0.0999 of USD 0.1 left today" in r["message"]


def test_other_failures_are_failed_with_the_key_redacted():
    r = oa.test(KEY, "keyring", opener=opener_of(http_error(429, "Too Many Requests"), []))
    assert (r["state"], r["status"]) == ("failed", 429) and "budget is spent" in r["message"]
    r = oa.test(KEY, "keyring", opener=opener_of(urllib.error.URLError(f"boom {KEY}"), []))
    assert (r["state"], r["status"]) == ("failed", None)
    assert KEY not in r["message"] and "cannot reach OpenAlex" in r["message"]
    r = oa.test(KEY, "keyring", opener=opener_of(Response(["not", "an", "object"]), []))
    assert (r["ok"], r["state"]) == (False, "failed") and "no rate_limit" in r["message"]


def test_the_cli_prints_json_and_exits_0_or_text_and_exits_by_ok(capsys, monkeypatch):
    monkeypatch.setattr(oa.apikeys, "lookup", lambda name: ("", None))
    assert oa.main(["test", "--json"], opener=opener_of(Response({"results": []}), [])) == 0
    assert json.loads(capsys.readouterr().out)["state"] == "no_key"
    assert oa.main(["test"], opener=opener_of(Response({"results": []}), [])) == 1
    assert capsys.readouterr().out.startswith("FAILED No OpenAlex API key set")
    monkeypatch.setattr(oa.apikeys, "lookup", lambda name: (KEY, "keyring"))
    assert oa.main(["test"], opener=opener_of(Response(RATE), [])) == 0
    assert capsys.readouterr().out.startswith("OK OpenAlex accepted")
