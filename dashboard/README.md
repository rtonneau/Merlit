# LiterArthur dashboard

A local web dashboard for the knowledge base: a Rust server (axum) that embeds a
Svelte + Vite front end in the binary. It listens on 127.0.0.1 only.

## Build

```bash
cd dashboard/web && npm install && npm run build   # writes web/dist
cd .. && cargo build                               # embeds web/dist
```

Build the front end before `cargo build`: the binary embeds `web/dist`.

## Run

```bash
cd dashboard
cargo run -- --root ..            # http://127.0.0.1:7878
cargo run -- --port 8000 --root <path-to-repo>
```

`--port` defaults to 7878; `--root` defaults to the current directory.
`GET /api/health` returns `{"status":"ok","root":"..."}`.

## Issue queue

The Issues view lists `issues/*.md`, shows the `.lite.md` passage at the page an issue
cites ("PDF p. N") next to that PDF page (vendored pdf.js in `web/public/pdfjs/`), and
saves a ruling: `status: open` becomes `decided` and a `## Decision` section is appended
(format: `issues/README.md`). Nothing is committed.

- `GET /api/issues`, `GET /api/issues/<id>` (issue plus passage), `POST /api/issues/<id>/ruling` with `{"text": "..."}`.
- `GET /api/pdf/<folder>` streams `$LITERARTHUR_PDF_ROOT/papers/<folder>/not_to_use/<stem>.pdf`.
  The variable is read at startup; when it is unset the endpoint answers 503 with a message.

## Search

At startup the server indexes `papers/*/*.lite.md` (including `*.si.lite.md`),
`papers/*/card.md` and `notes/*.md`. Each file is kept as written and as stripped text
with a map back to the original: math delimiters are removed, LaTeX symbol commands
become Unicode (`2 \( \mu \) m` becomes `2 µm`), `\mathrm{X}` becomes `X`, Markdown
emphasis and the page markers are dropped. A file watcher (`notify`) re-indexes a changed,
new or removed file without a restart.

- `GET /api/search?q=<text>&limit=<n>` (default 50, at most 500): plain text,
  case-insensitive, white space ignored on both sides (the OCR spaces formulas out).
  Answers `{query, total, indexed_files, hits}`; a hit has `file`, `paper`, `kind`
  (`lite`, `si`, `card`, `note`), `page` (PDF page of the nearest preceding marker, null
  for cards and notes), `offset` and the original text `before`, `matched`, `after`.
  A match that ends inside a formula shows the whole formula.

## Develop the front end

`cd web && npm run dev` serves Vite with `/api` proxied to port 7878.

## Test

```bash
cd dashboard && cargo test
```
