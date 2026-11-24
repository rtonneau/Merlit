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

## Develop the front end

`cd web && npm run dev` serves Vite with `/api` proxied to port 7878.

## Test

```bash
cd dashboard && cargo test
```
