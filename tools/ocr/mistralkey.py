"""Find the Mistral API key for the mistral-* scripts.

Lookup order:
  1. the MISTRAL_API_KEY environment variable (wins, for CI or a one-off run);
  2. the OS keyring, service "mistral", user "api_key", through the optional
     `keyring` package (Windows Credential Manager, macOS Keychain, Secret Service).

Store the key once per machine (hidden prompt, never on the command line):
  python -m pip install keyring
  python -m keyring set mistral api_key
"""

import os

SERVICE = "mistral"
USERNAME = "api_key"
MISSING = ("No Mistral API key: set MISTRAL_API_KEY, or store it in the OS keyring "
           "with: python -m keyring set mistral api_key")


def keyring_lookup():
    """Return the key from the OS keyring, or "" if keyring or the key is absent."""
    try:
        import keyring
        return (keyring.get_password(SERVICE, USERNAME) or "").strip()
    except Exception:  # no package, no backend, locked keyring: fall through quietly
        return ""


def get_key():
    """Return the API key; raise ValueError with setup advice if there is none."""
    key = os.environ.get("MISTRAL_API_KEY", "").strip() or keyring_lookup()
    if not key:
        raise ValueError(MISSING)
    return key
