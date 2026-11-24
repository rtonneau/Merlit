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

## Develop the front end

`cd web && npm run dev` serves Vite with `/api` proxied to port 7878.

## Test

```bash
cd dashboard && cargo test
```
