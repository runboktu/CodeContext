# CodeContext

CodeContext is a local-first Rust tool for AI coding agents working inside large codebases. Its job is to give an agent the smallest useful code context for a task, so the agent does not waste tokens repeatedly searching, reading broad files, or pasting noisy test logs into the conversation.

Large repositories are expensive for agents because context discovery is often messy: broad text search, full-file reads, duplicated exploration, and long verification output. CodeContext reduces that cost by indexing the repository, extracting symbols, resolving local import graph hints, building compact context bundles, running structural search, summarizing test output, and exposing MCP tools over stdio.

The binary is currently named `ace` for compatibility with the original Agent Context Engine prototype.

## Why CodeContext

Use CodeContext when an AI agent needs to:

- Understand a large project without reading the whole repository.
- Find relevant functions, classes, methods, tests, and references quickly.
- Build a token-bounded evidence bundle before editing code.
- Keep edits scoped to files that are actually related to the task.
- Summarize build or test failures into compact, actionable context.
- Integrate repository context retrieval through MCP.

The intended workflow is:

```text
User task -> CodeContext index/search/context bundle -> AI agent edits -> CodeContext test summary -> agent fixes/finishes
```

In other words, CodeContext turns repository exploration into a local indexing and retrieval problem instead of a token-heavy conversation problem.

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

For agent usage, the most important command is:

```bash
ace --repo /path/to/large/repo context "the coding task" --budget 12000
```

It returns a compact bundle with primary evidence, related tests, graph hints, suggested edit scope, and files to avoid unless needed.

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
