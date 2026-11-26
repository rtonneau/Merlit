"""apikeys.py: API keys from the environment or the OS keyring, with a fake keyring (never the real one)."""
import importlib.util
import io
import json
from pathlib import Path

import pytest

TOOLS = Path(__file__).resolve().parent.parent / "tools" / "base"


def load_module(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


apikeys = load_module("apikeys")


class FakeKeyring:
    def __init__(self, fail=False):
        self.store = {}
        self.fail = fail

    def get_password(self, service, user):
        if self.fail:
            raise RuntimeError("locked")
        return self.store.get((service, user))

    def set_password(self, service, user, value):
        self.store[(service, user)] = value

    def delete_password(self, service, user):
        del self.store[(service, user)]


@pytest.fixture
def kr(monkeypatch):
    fake = FakeKeyring()
    monkeypatch.setattr(apikeys, "_keyring", lambda: fake)
    for spec in apikeys.KEYS.values():
        monkeypatch.delenv(spec["env"], raising=False)
    return fake


def test_env_wins_over_keyring(kr, monkeypatch):
    kr.store[("openalex", "api_key")] = "from-keyring"
    monkeypatch.setenv("OPENALEX_API_KEY", "  from-env ")
    assert apikeys.lookup("openalex") == ("from-env", "env")


def test_keyring_fallback_and_absent(kr):
    kr.store[("crossref", "api_key")] = "tok"
    assert apikeys.lookup("crossref") == ("tok", "keyring")
    assert apikeys.lookup("openalex") == ("", None)


def test_missing_or_failing_keyring_is_absent(monkeypatch, kr):
    monkeypatch.setattr(apikeys, "_keyring", lambda: None)
    assert apikeys.get("openalex") == ""
    monkeypatch.setattr(apikeys, "_keyring", lambda: FakeKeyring(fail=True))
    assert apikeys.get("openalex") == ""


def test_store_without_keyring_raises(monkeypatch, kr):
    monkeypatch.setattr(apikeys, "_keyring", lambda: None)
    with pytest.raises(apikeys.ApiKeyError, match="keyring"):
        apikeys.store("openalex", "abc")


def test_status_never_holds_a_value(kr):
    kr.store[("openalex", "api_key")] = "secret-value-123"
    st = apikeys.status()
    assert set(st) == {"openalex", "crossref"}
    assert st["openalex"] == {"label": "OpenAlex API key", "env": "OPENALEX_API_KEY", "set": True, "source": "keyring"}
    assert st["crossref"]["set"] is False and st["crossref"]["source"] is None
    assert "secret-value-123" not in json.dumps(st)


def test_store_and_clear(kr):
    apikeys.store("openalex", " abc \n")
    assert kr.store[("openalex", "api_key")] == "abc"
    apikeys.clear("openalex")
    assert ("openalex", "api_key") not in kr.store
    apikeys.clear("openalex")  # clearing an absent key is fine


@pytest.mark.parametrize("name,value,match", [("nope", "x", "unknown"), ("openalex", "  ", "empty"),
                                              ("openalex", "a b", "white space")])
def test_store_refuses(kr, name, value, match):
    with pytest.raises(apikeys.ApiKeyError, match=match):
        apikeys.store(name, value)


def test_redact(kr, monkeypatch):
    kr.store[("openalex", "api_key")] = "oakey"
    monkeypatch.setenv("CROSSREF_PLUS_TOKEN", "crtok")
    text = "https://x/?api_key=oakey and Bearer crtok and extra"
    assert apikeys.redact(text, extra=["extra"]) == "https://x/?api_key=*** and Bearer *** and ***"


def test_cli_set_reads_stdin_and_prints_status(kr, capsys):
    assert apikeys.main(["set", "crossref"], stdin=io.StringIO("tok-1\n")) == 0
    assert kr.store[("crossref", "api_key")] == "tok-1"
    out = capsys.readouterr().out
    assert json.loads(out) == {"label": "Crossref Metadata Plus API key", "env": "CROSSREF_PLUS_TOKEN", "set": True,
                               "source": "keyring"}
    assert "tok-1" not in out


def test_cli_status_json_and_clear(kr, capsys):
    kr.store[("openalex", "api_key")] = "k"
    assert apikeys.main(["status", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["openalex"]["set"] is True
    assert apikeys.main(["clear", "openalex"]) == 0
    assert json.loads(capsys.readouterr().out)["set"] is False


def test_cli_errors(kr, capsys):
    assert apikeys.main(["set", "openalex"], stdin=io.StringIO("")) == 1
    assert "empty" in capsys.readouterr().err
    with pytest.raises(SystemExit) as e:
        apikeys.main(["set", "nope"])
    assert e.value.code == 2
