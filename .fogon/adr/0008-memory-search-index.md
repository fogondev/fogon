# ADR 0008: Search index of the markdown memory

Status: accepted (2026-12-06, by the human on FOGO-58: "A on all four"; recorded as D54 in `docs/DESIGN.md`, which
amends D10 to "full text first, vectors later")
Date: 2026-12-06
Issue: FOGO-58
Deciders: the human (D39). The Architect recommends; the Chief of Staff presents the options.

## Context

`memory_recall` (spec `.fogon/specs/FOGO-58.md`) searches the agent's role memory (`roles/<role>/MEMORY.md` in the
memory repo) and the project memory (`.fogon/` of the project's home repo) with a free-text query and returns the
best few entries. Markdown in git is the source of truth (D10); the index is only a way to search it, so it can
always be rebuilt from the files and never holds data of its own.

D10 says "índice (texto completo + vectores)" and the memory section says "Índice en SQLite con FTS5 y `sqlite-vec`".
The issue asks for full-text first and to present vectors (embeddings) as an option, not as the default, because
they need a model and new dependencies. Choosing an option without vectors therefore **amends D10** for the MVP;
that is why this is the human's call.

Size today: the four role `MEMORY.md` files of `fogondev/brigade-memory` hold zero entries (checked 2026-12-06) and
`.fogon/` of this project has about 100 markdown files. Even after months of use the corpus is expected to stay in
the thousands of short entries, well inside what any of the options handles in milliseconds.

What the index must give:

- Rank entries by relevance to a short query in English or Spanish (the brigade writes English; the human may not).
- Treat the query as plain words: an agent-provided query must never be able to inject search syntax or SQL.
- Pick up changes without a manual step: project files change during a run (the Architect writes a spec), role
  memory changes when the human approves a proposal.

How the trees were obtained: as in ADR 0007, `cargo add` in a throwaway worktree of `develop` (`876ca2d`), then
`cargo tree` and `cargo deny check licenses`. Nothing was built or run.

## Options considered

### Option A (recommended): SQLite FTS5 in memory, through the already approved `sqlx`

`fogon-markdown-memory` uses `sqlx` (already in `[workspace.dependencies]`, ADR 0004, features `sqlite-bundled`
and `runtime-tokio`) with an in-memory database (`sqlite::memory:`, one connection). The SQLite that
`libsqlite3-sys` 0.40.0 compiles is built with `-DSQLITE_ENABLE_FTS5` (checked in its `build.rs`), so FTS5 is already
in the binary. The server builds one FTS5 table at start (`tokenize = 'porter unicode61 remove_diacritics 2'`),
ranks with FTS5's built-in `bm25()` and cuts snippets with `snippet()`. Before each recall it compares a fingerprint
of the source files (path, size, modification time) with the one it indexed and rebuilds when it changed.

- New crates: **none**. New lock entries: none. Gate: unchanged.
- Uses `sqlx` in a second crate. ADR 0004 scoped `sea-query` to `fogon-sqlite`; `sqlx` had no such scope, but the
  human approved it for the state store, so this option asks to extend its use to the memory index. FTS5 statements
  cannot be written with `sea-query`, so this crate uses `sqlx::query` with bound parameters only (never string
  formatting of input), which `docs/DESIGN.md` already allows here: "FTS5 y `sqlite-vec` ... quedan dentro del
  backend de `MemoryPort`, no en el estado general".
- No index file on disk: nothing to migrate, lock, clean or corrupt; every server process has its own copy.

Pros: no new dependency; a real tokenizer (Unicode, diacritics folded so `migracion` finds `migración`, Porter
stemming for English), proven BM25 ranking and snippets; the query is turned into quoted terms, so FTS5 syntax in
the input is inert.
Cons: no semantic match (a query for "auth" does not find an entry that only says "login"); Porter stems English
only. Rebuilding on change costs a few milliseconds per thousand entries (measured by a test, not assumed: the spec
caps it).

### Option B: no index, an in-process scan with a hand-written scorer

Parse the files on every recall and score entries with a small BM25 written in Rust (about 150 lines with its
tokenizer), no SQLite at all.

Pros: no SQL, no `sqlx` in a second crate, the simplest moving parts.
Cons: Fogón owns tokenization (Unicode, diacritics, stemming) and ranking, and they are worse than FTS5's unless we
invest; the work is thrown away when a real index is needed. Also amends D10 ("índice en SQLite").

### Option C: FTS5 plus vectors (`sqlite-vec` and a local embedding model)

Option A plus semantic search: `sqlite-vec` 0.1.9 for vector search and `fastembed` 7.8.0 to compute embeddings with
a local ONNX model.

- Resolved tree: **176 new lock entries** (the lock grows from 267, with `rmcp` of ADR 0007 option A, to 443), including `ort` 2.0.0-rc.15 (ONNX
  Runtime; a release candidate whose build script downloads prebuilt native binaries), `hf-hub` (downloads the model
  from Hugging Face at first use: network access from the agents' machine), `image`, `rav1e`, `aws-lc-sys` and a
  second TLS stack.
- Gate: **11 license rejections** (among them `option-ext` MPL-2.0, `webpki-roots` CDLA-Permissive-2.0, `aws-lc-sys`,
  `rav1e` BSD-2-Clause and the image codecs), each needing a `deny.toml` exception.
- `sqlite-vec` registers itself as a SQLite extension through an `unsafe` FFI call; the workspace forbids
  `unsafe_code` and ADR 0004 turned extension loading off on purpose.
- A model of tens to hundreds of MB, downloaded at runtime, and CPU time per indexed entry.

Pros: finds entries by meaning, not only words; it is what D10 originally described.
Cons: everything above, for a corpus that is empty today. Not proposed for the MVP; it can be added later behind the
same port, because the index is rebuilt from the markdown and holds nothing of its own (the decision is cheap to
revisit once there is data, as D10's v2 note already plans for Graphiti).

## Decision

**Option A**, chosen by the human: SQLite FTS5 in memory through the already approved `sqlx`, used now also by
`fogon-markdown-memory`. Full-text search of real quality with zero new crates; vectors stay a later option behind
the same port. D54 amends D10 accordingly ("full text first, vectors later").

## Consequences

- A: `fogon-markdown-memory` depends on `sqlx` (workspace) and `tokio`; no `deny.toml` or lock change. The index
  lives only in the server's memory.
- B: no dependency at all in `fogon-markdown-memory` beyond the core; part 1 of the spec grows by about 150 lines.
- C: a DevOps sub-issue for 11 license exceptions, an exception to `unsafe_code = "forbid"` in one crate, network
  access for the model download, and a new ADR for the embedding model itself (a model is a dependency too).
