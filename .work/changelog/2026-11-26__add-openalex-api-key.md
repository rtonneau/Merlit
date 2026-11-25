---
bump: minor
floor: minor
---
- The Dashboard Settings view has an "API keys" card for an OpenAlex API key and a Crossref Plus token, stored in the OS keyring (never in a repository file); a key set by an environment variable is shown read-only.
- `authors.py fetch` (and the Authors view's fetch) sends the OpenAlex key and the Crossref Plus token when they are set, warns when they are not, and never prints a key.
- New `python tools/base/apikeys.py status|set|clear` to manage the keys from the command line; `keyring` joins `tools/requirements.txt`.
