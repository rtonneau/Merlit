# API keys live in the OS keyring, not in the machine settings file

_ADR 0005, recorded 2026-11-26 (session 2026-11-26__add-openalex-api-key)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

The Dashboard Settings view edits the machine settings file `env/<COMPUTERNAME>/settings.toml`, but that file is tracked in git (ADR 0002), so the OpenAlex API key and the Crossref Plus token are kept in the OS keyring instead (services `openalex` and `crossref`, user `api_key`, like the Mistral key), and an `OPENALEX_API_KEY` or `CROSSREF_PLUS_TOKEN` environment variable overrides the keyring. As a result the Settings view shows a key only as set or not set, every key read goes through one Python module, and the keys never reach git, logs or the browser.
