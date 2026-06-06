# ACE Stage 1 Development Report

## 1. Stage Summary

This stage delivers a runnable MVP of Agent Context Engine (ACE). ACE is a local-first command line tool that helps AI coding agents reduce token usage in large repositories by indexing repository files, extracting symbols, generating compact context bundles, and compressing noisy command or test output.

The implementation intentionally uses only the Python standard library so it can run without dependency installation or network access.

Main entrypoint:

```bash
python3 -m ace
```

Core source files:

- `ace/__main__.py`: CLI, SQLite storage, indexing, symbol extraction, context bundle generation, log compression, MCP JSON-line stub.
- `tests/test_ace.py`: MVP regression tests.
- `README.md`: quick usage guide.
- `agent-context-engine-design.md`: full design document.

## 2. Implemented Features

### 2.1 CLI Skeleton

ACE exposes a command line interface through:

```bash
python3 -m ace --help
```

Implemented commands:

```text
index          Build or refresh repository index
stats          Show index statistics
map            Show compact repository map
find-symbol    Find symbols by name
refs           Find text-candidate references for a symbol id
context        Build a token-bounded context bundle
test-summary   Run a command and summarize noisy output
record-fact    Record an evidence-backed session fact
mcp            Start JSON-lines MCP-compatible tool server stub
```

### 2.2 Local SQLite Index

ACE creates a local state directory:

```text
.ace/
  index.sqlite
  logs/
```

The index stores:

- Repository metadata.
- File metadata.
- Extracted symbols.
- Import-like graph edges.
- Session facts.
- Command run summaries.

The schema is initialized automatically when running:

```bash
python3 -m ace --repo . index
```

### 2.3 File Indexing

The indexer walks the repository and records file metadata:

- Relative path.
- Detected language.
- File size.
- Line count.
- Content hash.
- Whether the file looks like a test.
- Whether the file is generated.

Default skipped paths include:

```text
.git/
.ace/
node_modules/
target/
dist/
build/
.next/
.turbo/
vendor/
__pycache__/
.pytest_cache/
coverage/
```

Large binary-like or unsupported files are skipped.

### 2.4 Language Detection

Current language detection is extension-based, with basic shebang support for Python.

Supported MVP languages:

```text
Rust          .rs
TypeScript    .ts .tsx
JavaScript    .js .jsx
Python        .py
Go            .go
```

Unknown text files are still indexed as files, but symbols are not extracted from them.

### 2.5 Symbol Extraction

ACE extracts symbols using regex-based heuristics.

Supported symbol categories include:

```text
function
method
class
struct
interface
trait
enum
module
constant
type_alias
macro
test
```

Examples:

```bash
python3 -m ace --repo . find-symbol build_context
python3 -m ace --repo . find-symbol SessionTimeoutPolicy
```

Symbol results include:

- Symbol id.
- Name.
- Qualified name when available.
- Kind.
- Language.
- File path.
- Start and end lines.
- Confidence.

Current confidence is `heuristic` because this stage does not yet use tree-sitter or LSP.

### 2.6 Repository Map

The `map` command returns a compact overview of indexed files, sorted by rough importance:

```bash
python3 -m ace --repo . map --budget 2000
```

The output includes:

- File path.
- Language.
- Test flag.
- Line count.
- Symbol count.
- Estimated token budget used.

### 2.7 Reference Lookup

The `refs` command finds text-candidate references for a known symbol id:

```bash
python3 -m ace --repo . refs <symbol_id>
```

This stage uses identifier matching rather than LSP. Results are marked as:

```text
definition
text_candidate
```

This is useful as a first-pass reference finder, but it is not yet semantic proof.

### 2.8 Context Bundle Generation

The `context` command builds a token-bounded evidence bundle for a coding task:

```bash
python3 -m ace --repo . context "implement context bundle" --budget 12000
```

The bundle includes:

- Task id.
- Intent inference.
- Extracted keywords.
- Candidate symbols.
- Primary evidence snippets.
- Related tests.
- Session facts.
- Suggested edit scope.
- Avoid-unless-needed hints.
- Open questions.
- Estimated token usage.

Markdown output is also supported:

```bash
python3 -m ace --repo . context "implement context bundle" --budget 2000 --format markdown
```

### 2.9 Token Budgeting

This stage uses a simple token estimator:

```text
estimated_tokens = ceil(character_count / 4)
```

Context generation avoids adding snippets once the requested budget would be exceeded.

Example:

```bash
python3 -m ace --repo . context "implement context bundle" --budget 2000
```

The returned `budget` object shows:

```json
{
  "requested_tokens": 2000,
  "estimated_tokens": 1480,
  "trimmed": false
}
```

### 2.10 Test and Command Log Compression

The `test-summary` command runs a command, stores raw output under `.ace/logs/`, and returns a compact summary:

```bash
python3 -m ace --repo . test-summary python3 -m unittest discover -s tests -v
```

The summary includes:

- Command.
- Status.
- Exit code.
- Extracted failures.
- File and line locations.
- Important summary lines.
- Estimated token count.
- Raw log path.

### 2.11 Session Fact Recording

The `record-fact` command stores evidence-backed task memory:

```bash
python3 -m ace --repo . record-fact task-demo "build_context generates context bundles"
```

These facts can be included in future context bundles when the task id matches.

Current limitations:

- Facts are stored.
- Fact invalidation is designed but not fully implemented in this stage.

### 2.12 MCP JSON-Line Stub

The `mcp` command starts a simple JSON-lines server stub:

```bash
python3 -m ace --repo . mcp
```

Example request:

```json
{"tool":"find_symbol","arguments":{"repo":".","name":"build_context","limit":3}}
```

Example shell verification:

```bash
printf '%s\n' '{"tool":"find_symbol","arguments":{"repo":".","name":"build_context","limit":3}}' | python3 -m ace --repo . mcp
```

Implemented JSON-line tools:

```text
get_repo_map
find_symbol
find_references
build_context_bundle
```

This is not yet a full MCP protocol implementation. It is a minimal local integration stub with compatible tool semantics.

## 3. How to Verify the Current Stage

Run all commands from the current project directory:

```bash
cd /Users/mingshu/workspace/code/ai/cli/bigcode
```

### 3.1 Verify CLI Starts

Command:

```bash
python3 -m ace --help
```

Expected:

- Exit code `0`.
- Command list is printed.
- Commands include `index`, `context`, `test-summary`, and `mcp`.

### 3.2 Verify Index Creation

Command:

```bash
python3 -m ace --repo . index
```

Expected:

- Exit code `0`.
- JSON output includes:

```json
{
  "files_indexed": 8,
  "symbols_indexed": 64,
  "database": "/Users/mingshu/workspace/code/ai/cli/bigcode/.ace/index.sqlite"
}
```

Exact counts can change as source files are edited.

### 3.3 Verify Index Statistics

Command:

```bash
python3 -m ace --repo . stats
```

Expected:

- Exit code `0`.
- JSON output includes repository path, file count, symbol count, and language breakdown.

Recent observed output:

```json
{
  "repository": "/Users/mingshu/workspace/code/ai/cli/bigcode",
  "files": 8,
  "symbols": 64,
  "languages": [
    {
      "language": "python",
      "count": 4
    },
    {
      "language": "unknown",
      "count": 4
    }
  ]
}
```

### 3.4 Verify Symbol Lookup

Command:

```bash
python3 -m ace --repo . find-symbol build_context
```

Expected:

- Exit code `0`.
- JSON output includes symbol `build_context`.
- Path should be `ace/__main__.py`.

### 3.5 Verify Repository Map

Command:

```bash
python3 -m ace --repo . map --budget 2000
```

Expected:

- Exit code `0`.
- JSON output includes compact file metadata.
- `estimated_tokens` should be less than or equal to the requested budget.

### 3.6 Verify Context Bundle

Command:

```bash
python3 -m ace --repo . context "implement context bundle" --budget 2000 --format markdown
```

Expected:

- Exit code `0`.
- Markdown output includes:

```text
Primary Evidence
Related Tests
Suggested Edit Scope
```

Expected relevant files:

```text
ace/__main__.py
tests/test_ace.py
```

JSON form:

```bash
python3 -m ace --repo . context "implement context bundle" --budget 2000 --format json
```

Expected JSON sections:

```text
task
task_id
budget
interpretation
primary_evidence
related_tests
session_facts
suggested_edit_scope
avoid_unless_needed
open_questions
```

### 3.7 Verify Test Summary

Command:

```bash
python3 -m ace --repo . test-summary python3 -m unittest discover -s tests -v
```

Expected:

- Exit code `0`.
- Summary status should be `passed`.
- Raw log is written under `.ace/logs/`.

Recent observed output:

```json
{
  "command": "python3 -m unittest discover -s tests -v",
  "status": "passed",
  "exit_code": 0,
  "failures": [],
  "locations": [],
  "estimated_tokens": 18
}
```

### 3.8 Verify MCP JSON-Line Stub

Command:

```bash
printf '%s\n' '{"tool":"find_symbol","arguments":{"repo":".","name":"build_context","limit":3}}' | python3 -m ace --repo . mcp
```

Expected:

- Exit code `0`.
- Output starts with:

```json
{"ok": true, "result": {"symbols": [
```

The result should include `build_context`.

### 3.9 Verify Unit Tests

Command:

```bash
python3 -m unittest -v
```

Expected:

```text
Ran 4 tests
OK
```

Current tests cover:

- Indexing and symbol lookup.
- Context bundle generation with implementation and test files.
- Failure location extraction in log compression.
- MCP dispatch for context generation.

### 3.10 Verify Python Syntax

Command:

```bash
python3 -m py_compile ace/__main__.py tests/test_ace.py
```

Expected:

- Exit code `0`.
- No output.

## 4. Current Implementation Boundaries

This stage is useful, but intentionally modest. Important boundaries:

1. Symbol extraction is regex-based, not tree-sitter-based.
2. Reference lookup is text-candidate matching, not LSP semantic references.
3. The MCP server is a JSON-lines stub, not a complete MCP transport implementation.
4. Import graph edges are stored as external text candidates and are not yet resolved to local files.
5. Session fact invalidation is designed but not fully wired to file hash changes.
6. Token estimation uses `characters / 4`, not a model-specific tokenizer.
7. Structural search is not implemented as a separate command yet.
8. Embedding retrieval is not implemented.
9. There is no IDE extension.
10. There is no package install workflow beyond `python3 -m ace`.

These limitations are acceptable for Stage 1 because the goal was to build a working local MVP without external dependencies.

## 5. Suggested Stage 2 Plan

### 5.1 Add Real Structural Parsing

Replace or augment regex symbol extraction with tree-sitter.

Deliverables:

- Tree-sitter parser adapter interface.
- Rust, Python, TypeScript, JavaScript, and Go symbol extractors.
- More accurate symbol ranges.
- Better method and class nesting.

### 5.2 Add LSP Integration

Add optional language server support.

Deliverables:

- LSP client abstraction.
- `definition`, `references`, and `workspace/symbol` calls.
- Confidence levels such as `exact_lsp`.
- Fallback to current heuristic behavior when LSP is unavailable.

### 5.3 Resolve Import Graph

Improve graph edges from raw imports to local file and symbol links.

Deliverables:

- Language-specific import resolution.
- `file imports file` edges.
- Related-file ranking in context bundles.

### 5.4 Improve Context Ranking

Implement the full scoring formula from the design document:

```text
score =
  task_relevance * 0.30
+ symbol_proximity * 0.25
+ graph_distance_score * 0.20
+ test_coupling_score * 0.15
+ recent_change_score * 0.10
- token_cost_penalty
- duplicate_penalty
- low_confidence_penalty
```

Deliverables:

- Dedicated ranking module.
- Golden tests for misleading matches.
- Budget diagnostics.

### 5.5 Implement Full MCP Server

Replace the JSON-lines stub with a proper MCP server.

Deliverables:

- MCP-compatible transport.
- Tool schemas.
- Integration docs for Codex, Claude Code, Cursor, and Continue.

### 5.6 Add Fact Invalidation

Make session memory safe and reliable.

Deliverables:

- Evidence file hash validation.
- Branch-change staleness.
- `ace memory` inspection command.
- Stale fact exclusion from context bundles.

## 6. Stage 1 Acceptance Status

| Capability | Status |
|---|---|
| CLI starts and lists commands | Complete |
| Local SQLite index | Complete |
| File indexing | Complete |
| Basic language detection | Complete |
| Heuristic symbol extraction | Complete |
| Repository stats | Complete |
| Repository map | Complete |
| Symbol lookup | Complete |
| Text-candidate refs | Complete |
| Context bundle generation | Complete |
| Token budget enforcement | Complete |
| Test log compression | Complete |
| Session fact storage | Complete |
| MCP-style JSON-line stub | Complete |
| Unit tests | Complete |
| Full MCP protocol | Not started |
| Tree-sitter parsing | Not started |
| LSP semantic references | Not started |
| Embedding search | Not started |
| IDE extension | Not started |

## 7. Recommended Agent Workflow for This Stage

When using ACE with an AI coding agent:

1. Index the repository:

```bash
python3 -m ace --repo . index
```

2. Ask for a context bundle before manual file reads:

```bash
python3 -m ace --repo . context "describe the coding task here" --budget 12000
```

3. Use `find-symbol` when a function, class, struct, or method name is known:

```bash
python3 -m ace --repo . find-symbol build_context
```

4. Keep edits inside `suggested_edit_scope` unless evidence justifies expanding.

5. Run targeted verification through `test-summary`:

```bash
python3 -m ace --repo . test-summary python3 -m unittest discover -s tests -v
```

6. Use output summaries rather than pasting raw logs into the AI conversation.

## 8. File Inventory

```text
agent-context-engine-design.md   Full system design document
stage-1-development-report.md    This stage report
README.md                        Quick start and usage
pyproject.toml                   Python project metadata
.gitignore                       Runtime cache ignore rules
ace/__init__.py                  Package version marker
ace/__main__.py                  ACE implementation
tests/__init__.py                Test package marker
tests/test_ace.py                Unit tests
```

Runtime files:

```text
.ace/index.sqlite                Local index database
.ace/logs/                       Raw command logs from test-summary
__pycache__/                     Python bytecode cache
```

Runtime files are ignored by `.gitignore`.

