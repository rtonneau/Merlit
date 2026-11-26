# The Crossref contact e-mail lives in the machine settings file, not the keyring

_ADR 0006, recorded 2026-11-26 (session 2026-11-26__crossref-polite-pool)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

To use Crossref's free Polite pool, every request carries a Contact e-mail as `mailto`. That address is kept as `crossref_mailto` in the tracked machine settings file `env/<MACHINE>/settings.toml` (ADR 0002), overridden by `CROSSREF_MAILTO`, and is not kept in the OS keyring with the API keys (ADR 0005). It is not a secret: Crossref receives it on every request, and the private repository's commits already carry the user's address. Keeping it in the settings file keeps it visible, versioned and editable with the other settings. The accepted consequence is that the address is committed to git, once per machine.
