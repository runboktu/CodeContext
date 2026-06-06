---
name: agent-context-engine
description: Use ACE, the local Rust binary for token-efficient large-repository coding. Trigger when a user asks to index a repository, build compact code context, find symbols/references, run structural search, summarize test logs, use ACE MCP tools, or reduce AI agent token usage while editing code.
---

# Agent Context Engine

Use the local `ace` binary before broad source reads in large repositories.

## Workflow

1. Build or refresh the index:

```bash
cargo run -- --repo . index
```

If installed:

```bash
ace --repo . index
```

2. Ask ACE for focused context before reading files manually:

```bash
ace --repo . context "describe the coding task" --budget 12000
```

3. Use symbol and reference tools for known identifiers:

```bash
ace --repo . find-symbol MyClass
ace --repo . refs 123
```

4. Use structural search for code patterns:

```bash
ace --repo . structural "fun $NAME($$$ARGS)" --language kotlin
```

5. Compress noisy verification output:

```bash
ace --repo . test-summary -- cargo test
```

## Rules

- Prefer `context`, `find-symbol`, `refs`, `structural`, and `embed-search` before reading whole files.
- Treat `structural_parser` and `resolved_import` as stronger evidence than path-only matches.
- Keep edits inside `suggested_edit_scope` unless ACE evidence or test failures justify expanding.
- Use `test-summary` instead of pasting raw logs into the conversation.
- For exact semantic references, use `ace lsp ...` with a project language server when available.

## Install

```bash
scripts/install.sh
```

This builds `target/release/ace` and copies it to `$HOME/.local/bin/ace` by default.

