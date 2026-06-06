# Agent Context Engine Design and Implementation Plan

> For AI agents: read this document before implementation. The goal is to build a local context engine that helps coding agents modify large repositories with far fewer tokens by retrieving precise, evidence-backed code context instead of repeatedly reading broad file contents.

## 1. Summary

Agent Context Engine, abbreviated as ACE, is a local toolchain that sits between an AI coding agent and a large code repository.

The core idea is simple: do not let the model discover code context by repeatedly running broad text search and reading whole files. Instead, ACE builds local indexes over files, symbols, references, imports, tests, previous session facts, and verification output. When an agent needs context, ACE returns a compact "evidence bundle" containing only the smallest set of code snippets, symbol facts, dependency hints, and test signals needed for the current task.

ACE should be usable through:

- A CLI for humans and non-MCP agents.
- An MCP server for Codex, Claude Code, Cursor, Continue, and other AI coding tools.
- A future IDE extension for visual context inspection and manual overrides.

The first production target is a local developer workstation. The system must avoid cloud dependencies by default.

## 2. Problem Statement

AI agents waste tokens in large repositories because they lack precise code navigation. Common failure modes:

1. They read many repository files during cold start.
2. They use text search for semantic questions and get false positives.
3. They read entire files when only one function or type is relevant.
4. They rediscover the same context across multiple turns.
5. They broaden the edit scope unnecessarily.
6. They ingest long test logs instead of concise failure summaries.
7. They use embedding search as if semantic similarity were proof of code relevance.

ACE solves this by giving agents explicit tools for symbol-level retrieval, code graph traversal, structural search, context budgeting, and verification compression.

## 3. Goals

Functional goals:

- Build a local repository index that supports file, symbol, reference, import, and test lookup.
- Generate token-bounded evidence bundles for coding tasks.
- Expose deterministic retrieval tools through CLI and MCP.
- Cache session facts and invalidate them when source files change.
- Compress test and build output into actionable summaries.
- Track context usage so token savings can be measured.

Non-functional goals:

- Local-first and private by default.
- Incremental indexing after file changes.
- Works without network access.
- Multi-language architecture with graceful degradation.
- Useful within the first MVP for Rust, TypeScript, JavaScript, Python, and Go.
- Avoids requiring a full semantic code graph for every language before providing value.

Success metrics:

- Reduce average tokens per successful coding task by 50 percent or more on large repositories.
- Reduce repeated full-file reads by 80 percent or more.
- Keep small and medium feature tasks within a 8k to 20k context budget.
- Retrieve at least one relevant implementation file and one relevant test file for 90 percent of scoped bugfix tasks.
- Produce test failure summaries under 2k tokens for common failure outputs.

## 4. Non-Goals

ACE should not:

- Become a full AI coding agent.
- Replace the model's reasoning.
- Depend on a hosted code search platform.
- Require every repository to use the same build system.
- Promise perfect call graphs for dynamic languages.
- Treat embedding retrieval as authoritative.
- Modify source code directly in MVP, except optional generated cache files inside ACE's own state directory.

## 5. System Architecture

```mermaid
flowchart LR
  U["User Task"] --> A["AI Coding Agent"]
  A --> P["Context Policy Layer"]
  P --> R["Retrieval Planner"]

  R --> FI["File Index"]
  R --> SI["Symbol Index"]
  R --> RI["Reference Index"]
  R --> CG["Code Graph"]
  R --> SS["Structural Search"]
  R --> EI["Embedding Index (Optional)"]
  R --> TM["Test Map"]
  R --> SM["Session Memory"]

  FI --> BB["Evidence Bundle Builder"]
  SI --> BB
  RI --> BB
  CG --> BB
  SS --> BB
  EI --> BB
  TM --> BB
  SM --> BB

  BB --> TB["Token Budgeter"]
  TB --> A

  A --> VE["Verifier"]
  VE --> LC["Log Compressor"]
  LC --> SM
  LC --> A

  IDX["Indexer"] --> FI
  IDX --> SI
  IDX --> RI
  IDX --> CG
  IDX --> TM
```

### 5.1 Runtime Model

ACE runs as a local service or one-shot CLI process. The MVP can start with a CLI that loads a SQLite database and exits. The MCP server can reuse the same library code and keep the database connection open.

Recommended process modes:

- `ace index`: Build or refresh repository index.
- `ace context "<task>"`: Return a compact context bundle for a task.
- `ace find-symbol <name>`: Find symbols by name.
- `ace refs <symbol-id>`: Find references for a symbol.
- `ace test-summary <command>`: Run a command and summarize failures.
- `ace mcp`: Start MCP server.

### 5.2 Storage

Use SQLite for MVP. It is local, stable, easy to inspect, and enough for repository-scale symbol metadata.

Default state directory:

```text
.ace/
  index.sqlite
  logs/
  snapshots/
  config.toml
```

The `.ace/` directory should be ignored by git unless a repository explicitly chooses to commit configuration.

## 6. Core Concepts

### 6.1 Evidence Bundle

An evidence bundle is a structured response given to the AI agent. It includes:

- Task interpretation.
- Primary code snippets.
- Related symbols and definitions.
- Callers and callees.
- Relevant tests.
- Recent session facts.
- Risk notes.
- Explicit "do not read unless needed" hints.

The bundle must include file paths, line ranges, and content hashes for traceability.

### 6.2 Context Budget

A context budget is a hard token limit used by the bundle builder. The builder should prefer short, high-confidence snippets over long files.

Default budget allocation:

```text
Repository map:          2k tokens
Primary evidence:        8k tokens
Related tests:           4k tokens
Session memory:          2k tokens
Failure summaries:       4k tokens
Reserved model budget:   at least 40 percent of caller context window
```

### 6.3 Symbol Slice

A symbol slice is the smallest useful source range for a symbol:

- Function body for a function.
- Type declaration and fields for a struct/class/interface.
- Method signature and body for a method.
- Enum variants for an enum.
- Constant declaration for a constant.

Symbol slices are preferred over whole-file reads.

### 6.4 Session Fact

A session fact is a compact statement learned during a task, backed by source evidence or verification output.

Example:

```json
{
  "fact": "Session timeout is enforced in auth/middleware.rs by check_timeout.",
  "evidence": [
    {
      "path": "auth/middleware.rs",
      "start_line": 61,
      "end_line": 83,
      "content_hash": "sha256:..."
    }
  ],
  "invalidated_by": ["file_hash_change"]
}
```

Session facts must be invalidated when their evidence changes.

## 7. Component Design

### 7.1 CLI

The CLI is the first user-facing interface and should be implemented before MCP.

Commands:

```text
ace index [--repo PATH] [--force] [--language rust,ts,python,go]
ace map [--repo PATH] [--budget 2000]
ace find-symbol NAME [--kind function|type|method|constant] [--path PATH]
ace refs SYMBOL_ID [--limit 50]
ace context TASK [--budget 12000] [--format markdown|json]
ace structural PATTERN [--language rust|ts|python|go] [--path PATH]
ace test-summary COMMAND...
ace stats
ace mcp
```

CLI output must support JSON for agent consumption:

```text
ace context "fix idle session timeout" --format json
```

### 7.2 MCP Server

The MCP server exposes the same operations as tools. It should be thin: parse requests, call core library functions, return structured JSON.

MCP tools:

```text
get_repo_map(repo_path, token_budget)
find_symbol(repo_path, name, kind?, path_hint?, limit?)
find_references(repo_path, symbol_id, limit?)
get_symbol_slice(repo_path, symbol_id)
get_call_graph(repo_path, symbol_id, depth?, direction?)
structural_search(repo_path, language, pattern, path_hint?, limit?)
build_context_bundle(repo_path, task, token_budget, focus_paths?)
summarize_test_failure(repo_path, command, max_tokens?)
record_session_fact(repo_path, task_id, fact, evidence)
get_session_memory(repo_path, task_id?, token_budget?)
```

MCP responses must be concise and structured. Do not return giant raw logs or entire files by default.

### 7.3 Indexer

The indexer scans repository files and populates SQLite.

Indexer responsibilities:

- Respect ignore rules from `.gitignore`, `.ignore`, and ACE config.
- Skip generated files, dependency directories, binary files, and large files by default.
- Compute stable content hashes.
- Detect language by extension and optional shebang.
- Extract file-level metadata.
- Extract symbols using tree-sitter where possible.
- Query LSP adapters for definitions and references when available.
- Build import and dependency edges.
- Map tests to likely source files.

Default ignored paths:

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
*.min.js
*.lock
```

Large file defaults:

- Skip files larger than 1 MB unless configured.
- For files between 256 KB and 1 MB, index metadata but avoid storing full snippets.

### 7.4 Language Adapters

ACE should support language adapters behind a common trait or interface.

Required adapter capabilities:

```text
detect_language(path, content) -> Language
extract_symbols(path, content) -> Symbol[]
extract_imports(path, content) -> ImportEdge[]
find_structural_matches(pattern, path, content) -> Match[]
optional_lsp_capabilities() -> LspCapabilities
```

MVP adapters:

- Rust: tree-sitter-rust plus optional rust-analyzer.
- TypeScript and JavaScript: tree-sitter-typescript plus optional tsserver.
- Python: tree-sitter-python plus optional pyright.
- Go: tree-sitter-go plus optional gopls.

If LSP is unavailable, ACE must still provide file, symbol, import, and structural search using static parsing.

### 7.5 File Index

The file index stores repository files and metadata.

It is used for:

- Repository map generation.
- Ignore enforcement.
- Change detection.
- Snippet extraction.
- Token cost estimation.

### 7.6 Symbol Index

The symbol index stores declarations.

Symbol kinds:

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
variable
type_alias
macro
test
```

Each symbol has:

- ID.
- Name.
- Qualified name if available.
- File path.
- Start and end line.
- Signature range if available.
- Body range if available.
- Language.
- Parent symbol ID if nested.
- Content hash.

### 7.7 Reference Index

The reference index stores symbol usages.

MVP can populate references through:

- LSP when available.
- Heuristic identifier matching within same language and import scope.
- Structural search for known patterns.

Reference confidence levels:

```text
exact_lsp
structural
import_scope_heuristic
text_candidate
```

Only exact or structural references should be used as strong evidence.

### 7.8 Code Graph

The code graph stores relationships:

```text
file imports file
symbol defines symbol
symbol calls symbol
symbol implements symbol
symbol extends symbol
test covers symbol
file generated_by file
```

MVP graph can start with imports and test mapping. Call graph can be added incrementally.

### 7.9 Structural Search

Structural search finds AST patterns. Use `ast-grep` where available, or internal tree-sitter matching for MVP languages.

Examples:

```text
Find function calls:
  $FUNC($$$ARGS)

Find Rust impl blocks:
  impl $TRAIT for $TYPE { $$$BODY }

Find Python decorators:
  @$DECORATOR
  def $FUNC($$$ARGS): $$$BODY
```

Structural results should include matched code, AST kind, line range, and confidence.

### 7.10 Embedding Index

Embedding search is optional and off by default in MVP.

Rules:

- Use embeddings only for broad conceptual recall.
- Never treat embedding similarity as proof.
- Confirm important results with symbols, references, imports, tests, or structural matches.
- Store embeddings locally.
- Allow users to disable embeddings entirely.

### 7.11 Context Policy Layer

The context policy layer protects the token budget.

Policies:

- Prefer symbol slices over whole files.
- Prefer related tests over unrelated implementation details.
- Avoid reading generated or dependency files.
- Deduplicate snippets by hash and overlapping line ranges.
- Penalize low-confidence text-only matches.
- Return "need more context" explicitly if budget is too small.
- Require an expanded scope request before broadening beyond initial focus paths.

### 7.12 Retrieval Planner

The retrieval planner converts a task into search actions.

Input:

```json
{
  "task": "Fix idle session timeout so expired sessions return AuthError::SessionExpired",
  "focus_paths": ["auth/"],
  "token_budget": 12000
}
```

Planner stages:

1. Extract task keywords and candidate symbols.
2. Search symbol index.
3. Search file paths and test names.
4. Run structural search for high-value patterns.
5. Traverse import graph and references.
6. Add related tests.
7. Pull validated session facts.
8. Rank snippets.
9. Build final bundle under budget.

### 7.13 Evidence Bundle Builder

The bundle builder ranks and packages context.

Ranking formula:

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

Bundle sections:

```text
1. Task interpretation
2. Primary evidence
3. Related symbols
4. Relevant tests
5. Dependency and call graph hints
6. Session facts
7. Suggested edit scope
8. Files to avoid unless needed
9. Open questions or missing evidence
```

### 7.14 Token Budgeter

The token budgeter estimates token cost and enforces limits.

MVP can use a simple approximation:

```text
estimated_tokens = ceil(character_count / 4)
```

A later version can support model-specific tokenizers.

Budget behavior:

- Always reserve model reasoning budget.
- Trim low-scoring snippets first.
- Collapse long snippets to signatures and summaries.
- Keep line references even when snippet text is omitted.
- Return budget diagnostics.

### 7.15 Session Memory

Session memory stores task-local facts, decisions, and failures.

Memory types:

```text
source_fact
test_fact
decision
risk
edit_scope
failure_summary
```

Each memory item must include:

- Task ID.
- Fact text.
- Evidence references.
- Confidence.
- Created timestamp.
- Invalidation rules.

Invalidation rules:

- If evidence file hash changes, invalidate related facts.
- If git branch changes, mark facts as stale.
- If test result changes, mark old failure summaries as stale.
- If config changes, re-check ignore and language settings.

### 7.16 Verifier and Log Compressor

The verifier runs build or test commands and compresses output.

MVP command:

```text
ace test-summary cargo test session_timeout
```

Output format:

```json
{
  "command": "cargo test session_timeout",
  "status": "failed",
  "passed": 17,
  "failed": 1,
  "failures": [
    {
      "name": "test_absolute_timeout_expires_after_limit",
      "assertion": "expected AuthError::SessionExpired, got AuthError::StillActive",
      "locations": [
        {"path": "tests/session_timeout.rs", "line": 88},
        {"path": "auth/session.rs", "line": 142}
      ],
      "likely_cause": "absolute timeout uses last_activity_at instead of created_at"
    }
  ],
  "truncated_raw_output_path": ".ace/logs/..."
}
```

The compressor should identify:

- Failed test names.
- Assertion diffs.
- Stack traces.
- Compiler errors.
- File and line references.
- First meaningful error per failing group.

It should avoid returning the full raw output unless explicitly requested.

## 8. Data Model

SQLite schema draft:

```sql
CREATE TABLE repositories (
  id INTEGER PRIMARY KEY,
  root_path TEXT NOT NULL UNIQUE,
  config_hash TEXT,
  indexed_at TEXT NOT NULL
);

CREATE TABLE files (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  language TEXT,
  size_bytes INTEGER NOT NULL,
  line_count INTEGER NOT NULL,
  content_hash TEXT NOT NULL,
  is_test INTEGER NOT NULL DEFAULT 0,
  is_generated INTEGER NOT NULL DEFAULT 0,
  indexed_at TEXT NOT NULL,
  UNIQUE(repository_id, path)
);

CREATE TABLE symbols (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  file_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  qualified_name TEXT,
  kind TEXT NOT NULL,
  language TEXT NOT NULL,
  parent_symbol_id INTEGER,
  start_line INTEGER NOT NULL,
  end_line INTEGER NOT NULL,
  signature_start_line INTEGER,
  signature_end_line INTEGER,
  body_start_line INTEGER,
  body_end_line INTEGER,
  content_hash TEXT NOT NULL
);

CREATE INDEX idx_symbols_name ON symbols(repository_id, name);
CREATE INDEX idx_symbols_qualified_name ON symbols(repository_id, qualified_name);
CREATE INDEX idx_symbols_file ON symbols(file_id);

CREATE TABLE references (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  symbol_id INTEGER,
  file_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER NOT NULL,
  confidence TEXT NOT NULL,
  context_hash TEXT NOT NULL
);

CREATE TABLE graph_edges (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  source_kind TEXT NOT NULL,
  source_id INTEGER NOT NULL,
  target_kind TEXT NOT NULL,
  target_id INTEGER NOT NULL,
  edge_kind TEXT NOT NULL,
  confidence TEXT NOT NULL
);

CREATE INDEX idx_graph_source ON graph_edges(repository_id, source_kind, source_id);
CREATE INDEX idx_graph_target ON graph_edges(repository_id, target_kind, target_id);

CREATE TABLE snippets (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  file_id INTEGER NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER NOT NULL,
  content_hash TEXT NOT NULL,
  estimated_tokens INTEGER NOT NULL,
  summary TEXT
);

CREATE TABLE session_facts (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  task_id TEXT NOT NULL,
  fact_type TEXT NOT NULL,
  fact TEXT NOT NULL,
  confidence REAL NOT NULL,
  evidence_json TEXT NOT NULL,
  invalidation_json TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'valid',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE command_runs (
  id INTEGER PRIMARY KEY,
  repository_id INTEGER NOT NULL,
  command TEXT NOT NULL,
  exit_code INTEGER,
  status TEXT NOT NULL,
  raw_log_path TEXT,
  summary_json TEXT,
  created_at TEXT NOT NULL
);
```

## 9. Public API Contracts

### 9.1 Context Bundle JSON

```json
{
  "task": "fix idle session timeout",
  "task_id": "auto-or-user-provided-id",
  "budget": {
    "requested_tokens": 12000,
    "estimated_tokens": 9340,
    "trimmed": true
  },
  "interpretation": {
    "intent": "bugfix",
    "keywords": ["idle", "session", "timeout"],
    "candidate_symbols": ["SessionTimeoutPolicy", "check_timeout"]
  },
  "primary_evidence": [
    {
      "path": "auth/session.rs",
      "start_line": 37,
      "end_line": 92,
      "kind": "symbol_slice",
      "symbol": "SessionTimeoutPolicy",
      "confidence": "exact_lsp",
      "estimated_tokens": 460,
      "content": "..."
    }
  ],
  "related_tests": [
    {
      "path": "tests/session_timeout.rs",
      "start_line": 1,
      "end_line": 140,
      "reason": "test names and imports match primary symbols",
      "estimated_tokens": 1200,
      "content": "..."
    }
  ],
  "graph_hints": [
    {
      "kind": "calls",
      "from": "auth/middleware.rs:check_timeout",
      "to": "auth/session.rs:SessionTimeoutPolicy::is_expired",
      "confidence": "structural"
    }
  ],
  "session_facts": [
    {
      "fact": "Previous test failure showed absolute timeout using last_activity_at.",
      "evidence": ["command_run:42"],
      "status": "valid"
    }
  ],
  "suggested_edit_scope": [
    "auth/session.rs",
    "auth/middleware.rs",
    "tests/session_timeout.rs"
  ],
  "avoid_unless_needed": [
    {
      "path": "auth/oauth.rs",
      "reason": "name match only; no import or reference edge"
    }
  ],
  "open_questions": []
}
```

### 9.2 Symbol Result JSON

```json
{
  "symbols": [
    {
      "id": 123,
      "name": "check_timeout",
      "qualified_name": "auth::middleware::check_timeout",
      "kind": "function",
      "language": "rust",
      "path": "auth/middleware.rs",
      "start_line": 61,
      "end_line": 83,
      "signature": "fn check_timeout(session: &Session) -> Result<(), AuthError>",
      "confidence": "tree_sitter"
    }
  ]
}
```

### 9.3 Error Handling

Use structured errors:

```json
{
  "error": {
    "code": "INDEX_NOT_FOUND",
    "message": "Repository is not indexed. Run ace index first.",
    "suggested_command": "ace index --repo /path/to/repo"
  }
}
```

Common error codes:

```text
INDEX_NOT_FOUND
REPO_NOT_FOUND
LANGUAGE_UNSUPPORTED
LSP_UNAVAILABLE
BUDGET_TOO_SMALL
COMMAND_FAILED
FILE_IGNORED
SYMBOL_NOT_FOUND
```

## 10. Implementation Plan

### Phase 0: Project Skeleton

Goal: Create a working CLI with configuration and SQLite setup.

Tasks:

1. Create package structure.
2. Add CLI parser.
3. Add config loading.
4. Add `.ace/index.sqlite` initialization.
5. Add basic error types.
6. Add smoke tests for CLI startup.

Acceptance:

- `ace --help` works.
- `ace index --repo <path>` creates `.ace/index.sqlite`.
- Running from a non-repository directory gives a clear error.

### Phase 1: File Index

Goal: Index files safely and incrementally.

Tasks:

1. Implement ignore rule loader.
2. Implement file walker.
3. Detect binary files and large files.
4. Compute file hashes.
5. Store file rows in SQLite.
6. Add incremental re-index based on hash changes.
7. Add `ace stats`.

Acceptance:

- Dependency and generated directories are skipped.
- File count, language count, and skipped file count are shown.
- Re-running index is faster and only updates changed files.

### Phase 2: Symbol Index

Goal: Extract useful symbol slices for MVP languages.

Tasks:

1. Add language detection.
2. Add tree-sitter parsers for Rust, TypeScript, JavaScript, Python, and Go.
3. Implement symbol extraction per language.
4. Store symbol line ranges.
5. Implement `ace find-symbol`.
6. Implement `ace get-symbol-slice` internally.
7. Add fixture tests for each language.

Acceptance:

- Functions, methods, classes/types, enums, and tests are indexed.
- `ace find-symbol SessionTimeoutPolicy` returns path and line ranges.
- Symbol slice extraction returns only relevant lines.

### Phase 3: Imports, References, and Graph Hints

Goal: Add enough graph context to rank evidence.

Tasks:

1. Extract imports from supported languages.
2. Store file-to-file import edges.
3. Add reference candidates through identifier matching.
4. Mark reference confidence clearly.
5. Add optional LSP integration behind feature flags or config.
6. Implement `ace refs`.
7. Add graph traversal helpers.

Acceptance:

- Import graph is queryable.
- References are returned with confidence.
- LSP unavailable does not break indexing.

### Phase 4: Context Bundle Builder

Goal: Generate compact, ranked evidence bundles.

Tasks:

1. Implement task keyword extraction.
2. Search symbols, paths, tests, and references.
3. Implement scoring formula.
4. Implement token estimation.
5. Implement snippet deduplication.
6. Implement markdown and JSON bundle output.
7. Add `ace context`.

Acceptance:

- `ace context "fix session timeout" --budget 12000` returns primary evidence, tests, edit scope, and avoid hints.
- Output stays under budget.
- Long files are sliced or summarized.

### Phase 5: Session Memory

Goal: Avoid repeated rediscovery.

Tasks:

1. Add session facts table operations.
2. Implement evidence-backed fact recording.
3. Implement invalidation by file hash.
4. Include valid facts in context bundles.
5. Add CLI commands to inspect and clear memory.

Acceptance:

- Facts disappear or become stale when evidence files change.
- Context bundles include relevant valid facts.

### Phase 6: Verifier and Log Compressor

Goal: Compress build and test output into compact failure summaries.

Tasks:

1. Add command runner with timeout.
2. Store raw logs under `.ace/logs`.
3. Parse common compiler and test failure patterns.
4. Extract file and line references.
5. Link failures back to indexed symbols when possible.
6. Add `ace test-summary`.

Acceptance:

- Failed tests are summarized under requested token budget.
- Raw logs are preserved locally but not returned by default.
- File and line references are included when available.

### Phase 7: MCP Server

Goal: Expose ACE to AI coding agents.

Tasks:

1. Add MCP server entrypoint.
2. Register tools listed in section 7.2.
3. Convert CLI response structs into MCP-compatible JSON.
4. Add integration tests with simulated MCP calls.
5. Document agent usage rules.

Acceptance:

- `ace mcp` starts a server.
- MCP calls can build context bundles and find symbols.
- Responses are token-bounded and structured.

### Phase 8: Optional Embeddings

Goal: Add semantic recall without making it authoritative.

Tasks:

1. Add local embedding provider interface.
2. Chunk symbols and file summaries.
3. Store vectors locally.
4. Add semantic candidates to retrieval planner.
5. Require confirmation through non-embedding evidence before ranking as strong context.

Acceptance:

- Embeddings can be disabled.
- Semantic-only hits are marked as weak.
- Strong evidence still comes from symbols, graph, structure, or tests.

## 11. Recommended Repository Layout

If implementing in Rust:

```text
crates/
  ace-cli/
    src/main.rs
  ace-core/
    src/config.rs
    src/errors.rs
    src/indexer/
    src/languages/
    src/retrieval/
    src/budget/
    src/memory/
    src/verifier/
  ace-mcp/
    src/main.rs
tests/
  fixtures/
    rust/
    typescript/
    python/
    go/
docs/
  agent-usage.md
```

If implementing in TypeScript:

```text
packages/
  cli/
  core/
  mcp-server/
  language-adapters/
tests/
  fixtures/
docs/
```

The architecture is language-agnostic. Choose Rust if performance and native CLI quality are priorities. Choose TypeScript if MCP and editor integration speed are priorities.

## 12. Testing Strategy

### 12.1 Unit Tests

Required areas:

- Ignore rule handling.
- File hashing.
- Language detection.
- Symbol extraction per language.
- Token estimation.
- Snippet deduplication.
- Ranking formula.
- Session fact invalidation.
- Log parsing.

### 12.2 Fixture Tests

Create small fixture repositories:

```text
tests/fixtures/rust-auth/
tests/fixtures/ts-react-app/
tests/fixtures/python-service/
tests/fixtures/go-api/
```

Each fixture should include:

- Source files.
- Tests.
- Imports.
- One intentionally related symbol cluster.
- One misleading text-only match.

Expected behavior:

- ACE retrieves related implementation files.
- ACE retrieves related tests.
- ACE excludes misleading text-only matches or marks them weak.

### 12.3 Golden Bundle Tests

For a fixed task and fixture repo, assert stable bundle sections:

```text
Task: "fix idle session timeout"
Expected primary evidence:
- auth/session.rs
- auth/middleware.rs
Expected tests:
- tests/session_timeout.rs
Expected avoid:
- auth/oauth.rs
```

Do not assert exact token counts unless tokenizer is deterministic. Assert upper bounds.

### 12.4 Integration Tests

Scenarios:

- Cold index.
- Incremental index after changing one file.
- Context bundle generation.
- Test failure summarization.
- MCP tool call.

### 12.5 Performance Tests

Use synthetic repositories with:

- 1k files.
- 10k files.
- Large generated directories.
- Repeated symbol names.

Measure:

- Index time.
- Incremental index time.
- Context bundle latency.
- SQLite database size.
- Estimated token savings against baseline `rg + full file read`.

## 13. Agent Usage Rules

When an AI agent uses ACE, it should follow these rules:

1. Run `ace index` before first use.
2. Use `ace context` before reading source files manually.
3. Use `ace find-symbol` for named functions, types, methods, traits, classes, or interfaces.
4. Use `ace refs` before changing public behavior.
5. Read full files only when the evidence bundle says it is necessary.
6. Keep edits inside `suggested_edit_scope` unless there is clear evidence to expand scope.
7. Run targeted verification first.
8. Use `ace test-summary` to compress noisy failure output.
9. Record stable findings as session facts only when backed by evidence.
10. Treat semantic-only results as weak hints, not proof.

Suggested agent instruction:

```text
Before searching or reading many files, ask ACE for a context bundle. Prefer symbol slices, references, and related tests over full-file reads. Do not expand the edit scope unless ACE evidence or test failures justify it. Never rely on embedding-only matches as authoritative.
```

## 14. Security and Safety

Security requirements:

- Never upload code by default.
- Store indexes locally.
- Do not execute repository commands unless explicitly requested.
- Sanitize command strings in verifier mode.
- Avoid indexing secrets where possible.
- Respect `.gitignore` and ACE ignore config.
- Redact likely secrets from logs and context bundles.

Secret redaction patterns:

```text
API keys
Bearer tokens
Private keys
Passwords in environment-like assignments
Cloud credentials
```

Command execution policy:

- `ace test-summary` may execute commands.
- It must show the command before running in interactive mode.
- It must support timeouts.
- It must store raw logs locally.
- It must avoid shell interpolation where possible by using argv arrays.

## 15. Configuration

Example `.ace/config.toml`:

```toml
[index]
max_file_bytes = 1048576
large_file_metadata_only_bytes = 262144
respect_gitignore = true

[ignore]
paths = [
  "node_modules/",
  "target/",
  "dist/",
  "build/",
  ".next/",
  "vendor/"
]
patterns = [
  "*.min.js",
  "*.lock"
]

[languages]
rust = true
typescript = true
javascript = true
python = true
go = true

[lsp]
enabled = true
rust = "rust-analyzer"
typescript = "typescript-language-server"
python = "pyright-langserver"
go = "gopls"

[budget]
default_context_tokens = 12000
repo_map_tokens = 2000
related_tests_tokens = 4000
session_memory_tokens = 2000

[verifier]
timeout_seconds = 120
max_summary_tokens = 4000
redact_secrets = true

[embeddings]
enabled = false
provider = "local"
```

## 16. Risks and Mitigations

Risk: LSP setup is fragile.

Mitigation: Make LSP optional. Tree-sitter plus imports plus structural search should still work.

Risk: Dynamic languages produce incomplete references.

Mitigation: Mark reference confidence. Do not overstate heuristic matches.

Risk: Context bundle misses important files.

Mitigation: Return open questions and weak candidates. Allow agent to request a second bundle with expanded focus.

Risk: Indexing is too slow on very large repositories.

Mitigation: Respect ignore rules, skip large files, incremental indexing, parallel file parsing, and metadata-only indexing for large files.

Risk: Test log parser misses custom formats.

Mitigation: Start with generic file-line extraction and first-error grouping. Add language-specific parsers later.

Risk: Session memory becomes stale or misleading.

Mitigation: Evidence-backed facts only, file-hash invalidation, branch awareness, and confidence levels.

Risk: Embeddings return plausible but wrong context.

Mitigation: Embeddings stay optional and weak unless confirmed by code evidence.

## 17. Architecture Decisions

### ADR 1: Use SQLite for Local Index Storage

Decision: Use SQLite as the default index database.

Rationale:

- Local and private.
- Easy to inspect.
- Good enough for repository-scale metadata.
- Requires no server.
- Works with CLI and MCP modes.

Trade-offs:

- Not ideal for distributed indexing.
- Vector search may need an extension or separate store.

### ADR 2: Use Symbol and Structure Before Embeddings

Decision: Prioritize LSP, tree-sitter, code graph, and structural search over embeddings.

Rationale:

- Code modification needs precision.
- Symbols and references provide stronger evidence than semantic similarity.
- Embeddings are useful for recall but not for proof.

Trade-offs:

- Requires language adapters.
- More engineering complexity than pure RAG.

### ADR 3: Return Evidence Bundles Instead of Raw Search Results

Decision: The primary retrieval product is an evidence bundle.

Rationale:

- Agents need actionable context, not noisy search output.
- Bundles can enforce token budgets.
- Bundles can include edit scope, tests, and avoid hints.

Trade-offs:

- Ranking and packaging logic must be tested carefully.

### ADR 4: Keep ACE Agent-Agnostic

Decision: ACE does not become a coding agent and does not own patch application.

Rationale:

- Many AI coding agents already exist.
- ACE can provide value as infrastructure.
- MCP and CLI make integration broad.

Trade-offs:

- ACE relies on the caller to follow usage rules.

## 18. MVP Definition

The MVP is complete when:

- `ace index` builds a file and symbol index for at least Rust, TypeScript, Python, and Go fixtures.
- `ace find-symbol` returns useful symbol locations.
- `ace context` returns a token-bounded evidence bundle with primary snippets, related tests, suggested edit scope, and avoid hints.
- `ace test-summary` compresses a failing test output into a concise structured summary.
- `ace mcp` exposes at least `find_symbol`, `build_context_bundle`, and `summarize_test_failure`.
- There are golden tests proving misleading text matches do not dominate context.

## 19. Example End-to-End Flow

User asks:

```text
Fix the bug where idle sessions do not expire.
```

Agent calls:

```text
ace context "Fix the bug where idle sessions do not expire" --budget 12000 --format json
```

ACE returns:

- `auth/session.rs` symbol slice for timeout policy.
- `auth/middleware.rs` caller snippet.
- `tests/session_timeout.rs` related tests.
- Warning that `auth/oauth.rs` is a weak text-only match.
- Suggested edit scope.

Agent edits only suggested files.

Agent runs:

```text
ace test-summary cargo test session_timeout
```

ACE returns:

- One failed assertion.
- Relevant file and line.
- Likely mismatch between `created_at` and `last_activity_at`.

Agent fixes code and reruns targeted tests.

ACE records:

- Valid session fact about timeout enforcement.
- Passing verification result.

## 20. Developer Checklist

Before coding:

- Choose implementation language.
- Create CLI skeleton.
- Create `.ace/` state directory support.
- Add SQLite schema migration.
- Add fixture repositories.

During coding:

- Write fixture tests before implementation.
- Keep language adapters isolated.
- Mark confidence levels honestly.
- Avoid returning full files by default.
- Add token budget diagnostics to every bundle.

Before release:

- Test on at least one real large repository.
- Compare token estimate against baseline manual agent exploration.
- Validate ignore rules.
- Validate stale memory invalidation.
- Validate raw log redaction.
- Document MCP setup.

## 21. Future Extensions

Useful later features:

- IDE panel showing selected context and omitted candidates.
- Human approval for expanded edit scope.
- Repository-specific context policies.
- Team-shared but privacy-preserving index snapshots.
- More precise call graphs for supported languages.
- Symbol-level summaries generated locally.
- Model-specific tokenizers.
- Benchmark harness for token savings.
- Agent rules generator for `AGENTS.md`, `CLAUDE.md`, Cursor rules, and Continue rules.

## 22. Final Design Principle

ACE should make an AI coding agent behave less like a text scanner and more like a senior engineer with a good IDE:

- Find definitions before reading files.
- Find references before changing behavior.
- Read the smallest useful source slice.
- Prefer tests that prove the behavior.
- Keep track of what has already been learned.
- Compress noisy verification into actionable evidence.

If a feature does not help the agent retrieve smaller, more precise, more verifiable context, it should not be part of the MVP.
