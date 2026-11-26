---
bump: minor
floor: minor
---
- Crossref can now be used through its free Polite pool. Set a Contact e-mail (`crossref_mailto` in the machine settings, or `CROSSREF_MAILTO`); no account or key is needed. The pool is chosen automatically: Metadata Plus with the API key, else Polite with the e-mail, else Public.
- The Dashboard Settings card "API keys" is now "External services". It shows the Crossref pool in use and the Contact e-mail field, keeps the optional Metadata Plus API key, and has a Test connection button that checks Crossref's `x-api-pool` header.
- The Metadata Plus key is now sent in the documented header `crossref-api-key: Bearer <key>`. If Crossref rejects it, the run continues on Polite or Public with one warning.
- New `python tools/base/crossref.py status|test|work|search|bibtex`. Every Crossref request in the base goes through it, including the Authors fetch, mistral-ocr's reference resolution, and the ingestion and task agents (no more WebFetch to api.crossref.org). It retries HTTP 429 with bounded backoff, follows Crossref's rate-limit headers, and caches answers for 30 days in `.scratch/cache/crossref/` (`--no-cache` to bypass).
- `authors.py fetch` no longer warns about a missing paid Crossref key. With Public access it prints one note suggesting a Contact e-mail.
