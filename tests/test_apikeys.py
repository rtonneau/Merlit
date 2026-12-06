"""apikeys.py: API keys from the environment or the OS keyring, with a fake keyring (never the real one).

Only the read side is left in Python; `set`, `clear`, `status` and their tests moved to
`literarthur apikeys` (crates/cli/tests/apikeys.rs, crates/cli/src/apikeys.rs)."""
import importlib.util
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


def test_the_rust_entry_comes_before_the_python_one(kr):
    kr.store[("literarthur-openalex", "api_key")] = " from-rust "
    kr.store[("openalex", "api_key")] = "from-python"
    assert apikeys.lookup("openalex") == ("from-rust", "keyring")
    del kr.store[("literarthur-openalex", "api_key")]
    assert apikeys.lookup("openalex") == ("from-python", "keyring")
    kr.store[("literarthur-crossref", "api_key")] = "rust-only"
    assert apikeys.get("crossref") == "rust-only"


def test_an_unknown_name_raises(kr):
    with pytest.raises(apikeys.ApiKeyError, match="unknown"):
        apikeys.get("nope")
