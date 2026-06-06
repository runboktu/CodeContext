# ACE Stage 2 Development Report

## 1. Summary

Stage 2 migrates ACE from the Python MVP to a Rust binary and adds the missing product surfaces requested after Stage 1:

- Rust CLI binary.
- Java, Kotlin, and Android XML language support.
- Structural symbol extraction that no longer uses regex for symbol discovery.
- Import graph resolution to local files where possible.
- Improved ranking formula.
- MCP stdio server with tool schemas.
- LSP JSON-RPC client commands.
- Session fact invalidation by evidence file hash.
- Model-aware token estimation that is no longer `characters / 4`.
- Structural search command.
- Local embedding retrieval.
- VS Code extension scaffold.
- Package install script.
- Codex skill wrapper.

## 2. Main Files

```text
Cargo.toml                         Rust package definition
src/main.rs                        Rust ACE implementation
scripts/install.sh                 Build and install workflow
skills/agent-context-engine/SKILL.md Codex skill wrapper
ide/vscode/package.json            VS Code extension manifest
ide/vscode/extension.js            VS Code command implementation
README.md                          Rust usage guide
```

Legacy Python files are still present for history, but Rust is now the primary implementation.

## 3. Implemented Commands

```text
ace index
ace stats
ace map
ace find-symbol
ace refs
ace context
ace structural
ace embed-search
ace test-summary
ace record-fact
ace memory list
ace memory invalidate
ace lsp workspace-symbol
ace lsp definition
ace lsp references
ace mcp
```

## 4. Language Support

The Rust indexer detects and indexes:

```text
Rust          .rs
Python        .py
TypeScript    .ts .tsx
JavaScript    .js .jsx
Go            .go
Java          .java
Kotlin        .kt .kts
Android XML   AndroidManifest.xml and res/*.xml
```

Java/Kotlin support includes package declarations, imports, classes, interfaces, enums, objects, functions, and methods.

Android XML support extracts component symbols for:

```text
activity
service
receiver
provider
```

## 5. Stage 1 Boundaries Addressed

| Stage 1 Boundary | Stage 2 Status |
|---|---|
| Python implementation only | Replaced primary tool with Rust binary |
| Regex-based symbol extraction | Replaced with dependency-free structural parser |
| No Java/Kotlin/Android support | Added Java, Kotlin, and Android XML support |
| Text-candidate references only | Added structural identifier refs and optional LSP request commands |
| JSON-lines MCP stub | Replaced with MCP stdio Content-Length transport and tool schemas |
| Import graph unresolved | Added local import resolution for common module/package patterns |
| Session fact invalidation not wired | Added evidence file hash invalidation |
| Token estimation used characters / 4 | Added code-aware token estimator |
| No structural search | Added `ace structural` |
| No embedding retrieval | Added local hash embedding index and `ace embed-search` |
| No IDE extension | Added VS Code extension scaffold |
| No install workflow | Added `scripts/install.sh` |
| No skill wrapper | Added `skills/agent-context-engine/SKILL.md` |

## 6. Important Implementation Note

Superseded by Stage 3: Rust, Java, and Kotlin now use tree-sitter grammar crates directly. The dependency-free `structural_parser` backend remains as fallback for Python, TypeScript, JavaScript, Go, and Android XML.

Stage 2 originally shipped with the structural backend only. Stage 3 adds `tree-sitter-rust`, `tree-sitter-java`, and `tree-sitter-kotlin` without changing CLI commands, database schema, or MCP tools.

## 7. Verification Commands

Run from:

```bash
/Users/mingshu/workspace/code/ai/cli/bigcode
```

Format:

```bash
cargo fmt --check
```

Unit tests:

```bash
cargo test
```

Expected:

```text
running 3 tests
test tests::extracts_java_kotlin_android_symbols ... ok
test tests::structural_pattern_matches_pieces ... ok
test tests::token_estimator_is_not_char_div_four ... ok
```

Release binary:

```bash
cargo build --release
```

Expected binary:

```text
target/release/ace
```

Index:

```bash
cargo run -- --repo . index
```

Recent observed result:

```json
{
  "files_indexed": 15,
  "symbols_indexed": 197
}
```

Stats:

```bash
cargo run -- --repo . stats
```

Recent observed result included:

```json
{
  "files": 15,
  "symbols": 197,
  "graph_edges": 41,
  "embeddings": 212
}
```

Find symbol:

```bash
cargo run -- --repo . find-symbol build_context
```

Expected:

- Finds `build_context` in `src/main.rs`.
- May also find legacy Python symbol in `ace/__main__.py`.

Context bundle:

```bash
cargo run -- --repo . context "implement java kotlin android indexing" --budget 3000 --format markdown
```

Expected:

- Primary evidence includes Java/Kotlin/Android parser functions in `src/main.rs`.
- Related tests include the Rust unit test for Java/Kotlin/Android extraction.

Structural search:

```bash
cargo run -- --repo . structural 'fn $NAME($$$ARGS)' --language rust --limit 5
```

Expected:

- Returns Rust function lines from `src/main.rs`.

Embedding search:

```bash
cargo run -- --repo . embed-search "java kotlin android parser" --limit 3
```

Expected:

- Returns local hash-embedding candidates with `local_hash_embedding` confidence.

Test summary:

```bash
cargo run -- --repo . test-summary -- cargo test
```

Expected:

- Runs `cargo test`.
- Stores raw log under `.ace/logs/`.
- Returns compact status and summary.

MCP stdio:

```bash
python3 - <<'PY'
import json, subprocess
msg={"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}
body=json.dumps(msg,separators=(',',':'))
wire=f"Content-Length: {len(body)}\r\n\r\n{body}".encode()
p=subprocess.run(['cargo','run','--','--repo','.','mcp'],input=wire,stdout=subprocess.PIPE,stderr=subprocess.PIPE,cwd='.',timeout=20)
print(p.stdout.decode())
PY
```

Expected:

- Response uses `Content-Length`.
- Result lists ACE MCP tools.

## 8. Remaining Follow-Up

The next highest-value follow-ups are:

1. Add true tree-sitter grammar crates behind the existing parser boundary.
2. Add richer language-specific import resolution for Gradle Android modules.
3. Improve local embedding quality with a real local embedding model.
4. Package the VS Code extension as `.vsix`.
5. Add end-to-end fixture repositories for Java/Kotlin/Android CLI tests.
