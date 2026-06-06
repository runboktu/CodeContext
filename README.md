# Agent Context Engine

Agent Context Engine (ACE) is a local-first Rust CLI for token-efficient AI coding agents. It indexes repositories, extracts symbols with tree-sitter where available, resolves local import graph hints, builds compact context bundles, runs structural search, summarizes noisy verification output, exposes MCP tools over stdio, and provides a lightweight IDE extension scaffold.

## Build

```bash
cargo build --release
```

The binary is:

```bash
target/release/ace
```

Install locally:

```bash
scripts/install.sh
```

By default this copies the binary to `$HOME/.local/bin/ace`.

## Quick Start

```bash
cargo run -- --repo . index
cargo run -- --repo . stats
cargo run -- --repo . find-symbol build_context
cargo run -- --repo . context "fix idle session timeout" --budget 12000
cargo run -- --repo . structural "fn $NAME($$$ARGS)" --language rust
cargo run -- --repo . embed-search "java kotlin android parser"
cargo run -- --repo . test-summary -- cargo test
```

After install:

```bash
ace --repo . index
ace --repo . context "describe the coding task" --budget 12000
```

## Commands

```text
index          Build or refresh repository index
stats          Show index statistics
map            Show compact repository map
find-symbol    Find symbols by name
refs           Find references for a symbol id
context        Build a token-bounded context bundle
structural     Search by lightweight structural pattern
embed-search   Search local hash embeddings
test-summary   Run a command and summarize noisy output
record-fact    Record an evidence-backed session fact
memory         Inspect or invalidate session facts
lsp            Send workspace-symbol/definition/references requests to an LSP server
mcp            Start MCP stdio server
```

## Language Support

The Rust indexer supports these languages:

- Rust
- Python
- TypeScript
- JavaScript
- Go
- Java
- Kotlin
- Android XML (`AndroidManifest.xml` and `res/*.xml`)

Parser backend:

- Rust: `tree-sitter-rust`
- Java: `tree-sitter-java`
- Kotlin: `tree-sitter-kotlin`
- Python/TypeScript/JavaScript/Go/Android XML: dependency-free structural parser fallback

Tree-sitter symbols are marked with `confidence: "tree_sitter"`. Fallback symbols are marked with `confidence: "structural_parser"`.

## MCP

Start the MCP stdio server:

```bash
ace --repo . mcp
```

Implemented tools:

```text
get_repo_map
find_symbol
find_references
build_context_bundle
structural_search
embed_search
```

## Skill

The repository includes a Codex skill wrapper:

```text
skills/agent-context-engine/SKILL.md
```

Use this skill when an AI agent should call ACE before broad file reads.

## IDE Extension Scaffold

VS Code extension scaffold:

```text
ide/vscode/package.json
ide/vscode/extension.js
```

It exposes commands for indexing, context bundle generation, and test summaries.

## Verification

```bash
cargo fmt --check
cargo test
cargo build --release
cargo run -- --repo . index
cargo run -- --repo . context "implement java kotlin android indexing" --budget 3000 --format markdown
cargo run -- --repo . test-summary -- cargo test
```

Tree-sitter smoke check:

```bash
cargo run -- --repo . find-symbol extract_symbols_tree_sitter
```

Expected output includes `src/main.rs` with `confidence: "tree_sitter"`.
