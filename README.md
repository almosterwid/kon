# Kon

**Kon** is a full-stack **Rust** knowledge collector, Obsidian-style interactive knowledge graph, and claim-level fact-checking workbench built with **Dioxus 0.7** (SSR + WebAssembly hydration), **Axum**, **SQLx**, and **Tailwind CSS**.

Collect notes, clipped links, and documents; explore how concepts interconnect on a Rust/WASM Barnes-Hut force-directed canvas; and verify claims against live web evidence via **Firecrawl** and your choice of **Google Gemini**, local **Ollama**, or any **OpenAI-compatible** model.

---

## Modular Monolith Architecture

Kon deploys as a single binary built from a 11-crate Cargo workspace. Each bounded domain crate owns its repository, service logic, and public API, communicating only through public traits and an internal `tokio::sync::broadcast` event bus.

```text
                        ┌──────────────────────────────────────────────┐
                        │           crates/app (Dioxus 0.7)            │
                        │  SSR + WASM Hydration · Router · Signals     │
                        │  web-sys Canvas (Neural BG & Force Graph)    │
                        │  Axum Router · Tower Middleware · #[server]  │
                        └──────┬───────────────┬───────────────┬───────┘
                               │               │               │
         ┌─────────────────────┼───────────────┼───────────────┼─────────────────────┐
         ▼                     ▼               ▼               ▼                     ▼
  ┌─────────────┐       ┌────────────┐  ┌────────────┐  ┌──────────────┐     ┌───────────────┐
  │ crates/auth │       │crates/users│  │  crates/   │  │crates/graph  │     │    crates/    │
  │ Argon2id &  │       │ Profiles & │  │ knowledge  │  │ Barnes-Hut   │     │ verification  │
  │ Cookies +   │       │ Theme/RM   │  │ Notes/Tags │  │ Quadtree +   │     │ Claim Extract │
  │ Google OAuth│       │ Prefs      │  │ [[Links]]  │  │ Spatial Grid │     │ & Citations   │
  └──────┬──────┘       └─────┬──────┘  └─────┬──────┘  └──────┬───────┘     └───────┬───────┘
         │                    │               │                │                     │
         │                    │               │         ┌──────┴──────────┐          │
         │                    │               │         ▼                 ▼          ▼
         │                    │               │  ┌─────────────┐   ┌─────────────────────────┐
         │                    │               │  │   crates/   │   │ crates/integrations_    │
         │                    │               │  │ai_providers │   │       firecrawl         │
         │                    │               │  │ LlmProvider │   │ Search · Scrape · Crawl │
         │                    │               │  │ Gemini/OAI/ │   │ Hosted & Self-Hosted    │
         │                    │               │  │ Ollama +RL  │   └─────────────────────────┘
         │                    │               │  └──────┬──────┘
         │                    │               │         │          ┌─────────────────────────┐
         └────────────────────┴───────┬───────┴─────────┴─────────▶│  crates/import_export   │
                                      ▼                            │ MD/ZIP/PDF/DOCX/HTML/   │
                              ┌───────────────┐                    │ CSV/JSON/SVG/PNG        │
                              │crates/storage │                    └─────────────────────────┘
                              │ SQLx Pool     │
                              │ SQLite / PG   │
                              │ Migrations +  │
                              │ Seed + Jobs   │
                              └───────┬───────┘
                                      ▼
                              ┌───────────────┐
                              │  crates/core  │
                              │ Models · Err  │
                              │ ChaCha20 · Bus│
                              └───────────────┘
```

### Key Features

- **Knowledge Collection (`/collection`)**: Markdown editor with live split preview and `[[wikilinks]]`, URL clipping via Firecrawl, multi-format import (`.md`, Obsidian `.zip`, `.txt`, `.pdf`, `.docx`, `.html`, `.csv`, `.json`), Card & List views, "linked to" counts, and one-click **Convert to graph** concept extraction.
- **Obsidian-Style Knowledge Graph (`/graph`)**: Interactive `<canvas>` powered by a pure-Rust **Barnes-Hut Quadtree** ($O(N \log N)$ repulsion) and **Spatial Hash Grid** hit-testing compiled to WebAssembly. Supports zoom, pan, node dragging, hover neighbor highlighting, Global & Local (1-hop / 2-hop) modes, color by status/type/tag, filters, Backlinks panel, and SVG/PNG export.
- **Knowledge Checking Engine (`/verify`)**: Multi-stage pipeline (`Extract atomic claims → Generate queries → Gather web evidence via Firecrawl → Model evaluation`) storing timestamped verdicts (`Supported` / `Disputed` / `Unverified`), confidence scores, and cited URLs. Supports single-item checks, bulk topic checks via Tokio background jobs, re-checking for claim drift, and Accept / Edit / Reject user reviews.
- **Pluggable AI Providers (`/settings`)**: Unified `LlmProvider` async trait (`complete`, `stream`, `embed`) with adapters for **Google Gemini**, **Ollama**, and any **OpenAI-compatible** endpoint (LM Studio, llama.cpp server, vLLM, OpenRouter). API keys are encrypted at rest with **ChaCha20-Poly1305** and never sent back to the client.
- **Authentication (`/auth`)**: Email + password hashed with **Argon2id**, `HttpOnly; SameSite=Lax` cookie sessions, plus optional **Google OAuth2** sign-in.
- **Visual Craft & Accessibility**: Animated neural network background driven from Rust (`web-sys`) visible behind Apple-style frosted glass panels, **Midnight** and **Light** themes (persisted per user, defaulting to system preference), keyboard navigation, and a **Reduced Motion** toggle.

---

## Local Setup

### Prerequisites
- Rust toolchain (`rustup` with `wasm32-unknown-unknown` target)
- Dioxus CLI (`dx` 0.7+): `cargo install dioxus-cli`

### Run in Development (SQLite)

```bash
cp .env.example .env
rustup target add wasm32-unknown-unknown

# Launch Dioxus fullstack dev server (SSR + WASM hydration + automatic Tailwind CSS)
dx serve --package neurovault-app --platform web
```

On first run, Kon automatically creates `neurovault.db`, applies SQLx migrations, and seeds a realistic research vault (plus a demo account: `researcher@neurovault.app` / `neurovault-demo`) so the graph, collection, and verification history are immediately alive.

### Switching to PostgreSQL

Update `DATABASE_URL` in `.env` — no code changes required:

```env
DATABASE_URL=postgres://neurovault:neurovault@localhost:5432/neurovault
```

On startup, `neurovault-storage` automatically detects `postgres://` and applies the PostgreSQL migrations under `crates/storage/migrations/postgres/`.

### S3-Compatible Object Storage (IDrive e2, Backblaze B2, Cloudflare R2, MinIO)

By default, Kon extracts text from uploaded documents and stores notes directly in PostgreSQL/SQLite. To also archive original binary files (`.pdf`, `.docx`, `.zip`) with **SHA-256 deduplication**, **per-user quotas**, **reference-counted garbage collection**, and **direct presigned downloads** (bypassing server RAM), set these environment variables:

```env
# Example: IDrive e2 (copy your bucket's exact endpoint from the IDrive e2 console)
S3_ENDPOINT=https://your-region-endpoint.idrivee2.com
S3_BUCKET=kon-files
S3_REGION=us-east-1
S3_ACCESS_KEY_ID=your-access-key-id
S3_SECRET_ACCESS_KEY=your-secret-access-key

# Optional quotas (defaults shown)
MAX_UPLOAD_MB=5
MAX_USER_STORAGE_MB=50
MAX_USER_ATTACHMENTS=25
```

- **Backblaze B2**: Set `S3_ENDPOINT=https://s3.<region>.backblazeb2.com` (Kon automatically detects `S3_REGION` from Backblaze B2 endpoints if omitted).
- **Cloudflare R2**: Set `S3_ENDPOINT=https://<account_id>.r2.cloudflarestorage.com` (`S3_REGION` auto-detects as `auto`).
- **Migrating between S3 providers later**: Because objects are content-addressed under `blobs/<sha256>`, switching providers only requires syncing the bucket with `rclone copy old_s3:kon-files new_s3:kon-files` and updating the 5 `S3_*` environment variables.

---

## Docker & Optional Services

Run Kon standalone:

```bash
docker compose up --build
```

Run with **local Ollama** and **self-hosted Firecrawl**:

```bash
FIRECRAWL_BASE_URL=http://firecrawl:3002 \
OLLAMA_BASE_URL=http://ollama:11434 \
docker compose --profile ollama --profile firecrawl up --build
```

Run with **PostgreSQL**:

```bash
DATABASE_URL=postgres://neurovault:neurovault@127.0.0.1:5433/neurovault \
docker compose --profile postgres up --build
```

---

## Testing & Quality Checks

```bash
# Run unit & integration tests (verification pipeline, import/export, Barnes-Hut graph engine, crypto)
cargo test --workspace

# Format & lint
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```
