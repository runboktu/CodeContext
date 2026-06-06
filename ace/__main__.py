from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import sys
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterable


DEFAULT_IGNORED_DIRS = {
    ".git",
    ".ace",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".turbo",
    "vendor",
    "__pycache__",
    ".pytest_cache",
    "coverage",
}

DEFAULT_IGNORED_SUFFIXES = {
    ".lock",
    ".min.js",
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".webp",
    ".pdf",
    ".zip",
    ".tar",
    ".gz",
    ".wasm",
    ".class",
    ".o",
    ".a",
    ".so",
    ".dylib",
    ".dll",
}

LANGUAGE_BY_SUFFIX = {
    ".rs": "rust",
    ".ts": "typescript",
    ".tsx": "typescript",
    ".js": "javascript",
    ".jsx": "javascript",
    ".py": "python",
    ".go": "go",
}

SYMBOL_PATTERNS: dict[str, list[tuple[str, re.Pattern[str]]]] = {
    "rust": [
        ("function", re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("struct", re.compile(r"^\s*(?:pub\s+)?struct\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("enum", re.compile(r"^\s*(?:pub\s+)?enum\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("trait", re.compile(r"^\s*(?:pub\s+)?trait\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("module", re.compile(r"^\s*(?:pub\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("macro", re.compile(r"^\s*macro_rules!\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
    ],
    "typescript": [
        ("function", re.compile(r"^\s*(?:export\s+)?(?:async\s+)?function\s+([A-Za-z_$][A-Za-z0-9_$]*)\b")),
        ("class", re.compile(r"^\s*(?:export\s+)?class\s+([A-Za-z_$][A-Za-z0-9_$]*)\b")),
        ("interface", re.compile(r"^\s*(?:export\s+)?interface\s+([A-Za-z_$][A-Za-z0-9_$]*)\b")),
        ("type_alias", re.compile(r"^\s*(?:export\s+)?type\s+([A-Za-z_$][A-Za-z0-9_$]*)\b")),
        ("constant", re.compile(r"^\s*(?:export\s+)?const\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=")),
        ("method", re.compile(r"^\s*(?:public\s+|private\s+|protected\s+)?(?:async\s+)?([A-Za-z_$][A-Za-z0-9_$]*)\s*\([^)]*\)\s*[:{]")),
    ],
    "javascript": [
        ("function", re.compile(r"^\s*(?:export\s+)?(?:async\s+)?function\s+([A-Za-z_$][A-Za-z0-9_$]*)\b")),
        ("class", re.compile(r"^\s*(?:export\s+)?class\s+([A-Za-z_$][A-Za-z0-9_$]*)\b")),
        ("constant", re.compile(r"^\s*(?:export\s+)?const\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=")),
        ("method", re.compile(r"^\s*(?:async\s+)?([A-Za-z_$][A-Za-z0-9_$]*)\s*\([^)]*\)\s*{")),
    ],
    "python": [
        ("function", re.compile(r"^\s*def\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("function", re.compile(r"^\s*async\s+def\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("class", re.compile(r"^\s*class\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
    ],
    "go": [
        ("function", re.compile(r"^\s*func\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("method", re.compile(r"^\s*func\s+\([^)]*\)\s+([A-Za-z_][A-Za-z0-9_]*)\b")),
        ("struct", re.compile(r"^\s*type\s+([A-Za-z_][A-Za-z0-9_]*)\s+struct\b")),
        ("interface", re.compile(r"^\s*type\s+([A-Za-z_][A-Za-z0-9_]*)\s+interface\b")),
    ],
}


@dataclass(frozen=True)
class FileRecord:
    path: str
    language: str | None
    size_bytes: int
    line_count: int
    content_hash: str
    is_test: bool
    is_generated: bool


@dataclass(frozen=True)
class SymbolRecord:
    name: str
    qualified_name: str | None
    kind: str
    language: str
    start_line: int
    end_line: int
    signature_start_line: int
    signature_end_line: int
    body_start_line: int
    body_end_line: int
    content_hash: str


class AceError(RuntimeError):
    def __init__(self, code: str, message: str, suggested_command: str | None = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.suggested_command = suggested_command

    def as_json(self) -> dict[str, Any]:
        payload: dict[str, Any] = {"code": self.code, "message": self.message}
        if self.suggested_command:
            payload["suggested_command"] = self.suggested_command
        return {"error": payload}


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat()


def repo_root(path: str | None) -> Path:
    root = Path(path or os.getcwd()).resolve()
    if not root.exists():
        raise AceError("REPO_NOT_FOUND", f"Repository path does not exist: {root}")
    return root


def state_dir(root: Path) -> Path:
    return root / ".ace"


def db_path(root: Path) -> Path:
    return state_dir(root) / "index.sqlite"


def connect(root: Path, create: bool = False) -> sqlite3.Connection:
    if create:
        state_dir(root).mkdir(parents=True, exist_ok=True)
    path = db_path(root)
    if not path.exists() and not create:
        raise AceError("INDEX_NOT_FOUND", "Repository is not indexed. Run ace index first.", f"ace index --repo {root}")
    conn = sqlite3.connect(path)
    conn.row_factory = sqlite3.Row
    return conn


def init_schema(conn: sqlite3.Connection) -> None:
    conn.executescript(
        """
        CREATE TABLE IF NOT EXISTS repositories (
          id INTEGER PRIMARY KEY,
          root_path TEXT NOT NULL UNIQUE,
          config_hash TEXT,
          indexed_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS files (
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

        CREATE TABLE IF NOT EXISTS symbols (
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

        CREATE INDEX IF NOT EXISTS idx_symbols_name ON symbols(repository_id, name);
        CREATE INDEX IF NOT EXISTS idx_symbols_qualified_name ON symbols(repository_id, qualified_name);
        CREATE INDEX IF NOT EXISTS idx_symbols_file ON symbols(file_id);

        CREATE TABLE IF NOT EXISTS graph_edges (
          id INTEGER PRIMARY KEY,
          repository_id INTEGER NOT NULL,
          source_kind TEXT NOT NULL,
          source_id INTEGER NOT NULL,
          target_kind TEXT NOT NULL,
          target_id INTEGER NOT NULL,
          edge_kind TEXT NOT NULL,
          confidence TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_graph_source ON graph_edges(repository_id, source_kind, source_id);
        CREATE INDEX IF NOT EXISTS idx_graph_target ON graph_edges(repository_id, target_kind, target_id);

        CREATE TABLE IF NOT EXISTS session_facts (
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

        CREATE TABLE IF NOT EXISTS command_runs (
          id INTEGER PRIMARY KEY,
          repository_id INTEGER NOT NULL,
          command TEXT NOT NULL,
          exit_code INTEGER,
          status TEXT NOT NULL,
          raw_log_path TEXT,
          summary_json TEXT,
          created_at TEXT NOT NULL
        );
        """
    )
    conn.commit()


def get_repository_id(conn: sqlite3.Connection, root: Path) -> int:
    now = utc_now()
    conn.execute(
        """
        INSERT INTO repositories(root_path, config_hash, indexed_at)
        VALUES(?, ?, ?)
        ON CONFLICT(root_path) DO UPDATE SET indexed_at=excluded.indexed_at
        """,
        (str(root), "default", now),
    )
    conn.commit()
    row = conn.execute("SELECT id FROM repositories WHERE root_path = ?", (str(root),)).fetchone()
    if row is None:
        raise AceError("INDEX_NOT_FOUND", "Repository row could not be created")
    return int(row["id"])


def should_skip(path: Path, root: Path) -> bool:
    rel_parts = path.relative_to(root).parts
    if any(part in DEFAULT_IGNORED_DIRS for part in rel_parts):
        return True
    name = path.name
    return any(name.endswith(suffix) for suffix in DEFAULT_IGNORED_SUFFIXES)


def is_binary(data: bytes) -> bool:
    return b"\0" in data[:4096]


def detect_language(path: Path, text: str) -> str | None:
    suffix = path.suffix.lower()
    if suffix in LANGUAGE_BY_SUFFIX:
        return LANGUAGE_BY_SUFFIX[suffix]
    if path.name == "Dockerfile":
        return "dockerfile"
    if text.startswith("#!/") and "python" in text.splitlines()[0]:
        return "python"
    return None


def is_test_file(rel_path: str, language: str | None) -> bool:
    lowered = rel_path.lower()
    if "/test" in lowered or "\\test" in lowered or lowered.startswith("test"):
        return True
    if language == "rust" and (lowered.endswith("_test.rs") or "/tests/" in lowered):
        return True
    if language in {"typescript", "javascript"} and re.search(r"\.(test|spec)\.[tj]sx?$", lowered):
        return True
    if language == "python" and (Path(lowered).name.startswith("test_") or lowered.endswith("_test.py")):
        return True
    if language == "go" and lowered.endswith("_test.go"):
        return True
    return False


def sha256_text(text: str) -> str:
    return "sha256:" + hashlib.sha256(text.encode("utf-8", errors="ignore")).hexdigest()


def line_range_text(lines: list[str], start_line: int, end_line: int) -> str:
    return "\n".join(lines[start_line - 1 : end_line])


def estimate_tokens(text: str) -> int:
    return max(1, (len(text) + 3) // 4)


def indexed_files(root: Path, max_file_bytes: int = 1_048_576) -> Iterable[tuple[Path, str, FileRecord]]:
    for current_root, dirnames, filenames in os.walk(root):
        current = Path(current_root)
        dirnames[:] = [d for d in dirnames if not should_skip(current / d, root)]
        for filename in filenames:
            path = current / filename
            if should_skip(path, root):
                continue
            try:
                size = path.stat().st_size
            except OSError:
                continue
            if size > max_file_bytes:
                continue
            try:
                data = path.read_bytes()
            except OSError:
                continue
            if is_binary(data):
                continue
            try:
                text = data.decode("utf-8")
            except UnicodeDecodeError:
                try:
                    text = data.decode("utf-8", errors="ignore")
                except UnicodeError:
                    continue
            rel_path = path.relative_to(root).as_posix()
            language = detect_language(path, text)
            lines = text.splitlines()
            yield (
                path,
                text,
                FileRecord(
                    path=rel_path,
                    language=language,
                    size_bytes=size,
                    line_count=len(lines),
                    content_hash=sha256_text(text),
                    is_test=is_test_file(rel_path, language),
                    is_generated=False,
                ),
            )


def find_block_end(lines: list[str], start_idx: int, language: str) -> int:
    if language == "python":
        base_indent = len(lines[start_idx]) - len(lines[start_idx].lstrip())
        end = start_idx + 1
        for idx in range(start_idx + 1, len(lines)):
            stripped = lines[idx].strip()
            if not stripped:
                end = idx + 1
                continue
            indent = len(lines[idx]) - len(lines[idx].lstrip())
            if indent <= base_indent and not stripped.startswith("#"):
                break
            end = idx + 1
        return end

    balance = 0
    seen_open = False
    for idx in range(start_idx, len(lines)):
        line = strip_string_literals(lines[idx])
        balance += line.count("{")
        if "{" in line:
            seen_open = True
        balance -= line.count("}")
        if seen_open and balance <= 0:
            return idx + 1
        if not seen_open and idx > start_idx and lines[idx].strip().endswith(";"):
            return idx + 1
    return min(len(lines), start_idx + 25)


def strip_string_literals(line: str) -> str:
    return re.sub(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'', '""', line)


def extract_symbols(text: str, language: str | None) -> list[SymbolRecord]:
    if language not in SYMBOL_PATTERNS:
        return []
    lines = text.splitlines()
    symbols: list[SymbolRecord] = []
    for idx, line in enumerate(lines):
        for kind, pattern in SYMBOL_PATTERNS[language]:
            match = pattern.search(line)
            if not match:
                continue
            name = match.group(1)
            symbol_kind = "test" if is_test_symbol(name, line, language) else kind
            end_line = find_block_end(lines, idx, language)
            snippet = line_range_text(lines, idx + 1, end_line)
            symbols.append(
                SymbolRecord(
                    name=name,
                    qualified_name=name,
                    kind=symbol_kind,
                    language=language,
                    start_line=idx + 1,
                    end_line=end_line,
                    signature_start_line=idx + 1,
                    signature_end_line=idx + 1,
                    body_start_line=idx + 1,
                    body_end_line=end_line,
                    content_hash=sha256_text(snippet),
                )
            )
            break
    return symbols


def is_test_symbol(name: str, line: str, language: str) -> bool:
    lowered = name.lower()
    if lowered.startswith("test"):
        return True
    if language in {"typescript", "javascript"} and re.search(r"\b(it|test|describe)\s*\(", line):
        return True
    return False


def extract_imports(text: str, language: str | None) -> list[str]:
    imports: list[str] = []
    patterns = {
        "rust": [re.compile(r"^\s*use\s+([^;]+);"), re.compile(r"^\s*mod\s+([A-Za-z_][A-Za-z0-9_]*);")],
        "typescript": [re.compile(r"^\s*import\s+.*?from\s+['\"]([^'\"]+)['\"]"), re.compile(r"^\s*import\s+['\"]([^'\"]+)['\"]")],
        "javascript": [re.compile(r"^\s*import\s+.*?from\s+['\"]([^'\"]+)['\"]"), re.compile(r"^\s*const\s+.*?=\s+require\(['\"]([^'\"]+)['\"]\)")],
        "python": [re.compile(r"^\s*import\s+([A-Za-z0-9_., ]+)"), re.compile(r"^\s*from\s+([A-Za-z0-9_.]+)\s+import\s+")],
        "go": [re.compile(r"^\s*import\s+\"([^\"]+)\"")],
    }
    for line in text.splitlines():
        for pattern in patterns.get(language or "", []):
            match = pattern.search(line)
            if match:
                imports.append(match.group(1).strip())
    return imports


def index_repo(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root, create=True)
    init_schema(conn)
    repository_id = get_repository_id(conn, root)
    now = utc_now()
    seen_paths: set[str] = set()
    file_count = 0
    symbol_count = 0
    edge_count = 0

    for _path, text, record in indexed_files(root):
        if args.language and record.language not in set(args.language.split(",")):
            continue
        seen_paths.add(record.path)
        file_count += 1
        conn.execute(
            """
            INSERT INTO files(repository_id, path, language, size_bytes, line_count, content_hash, is_test, is_generated, indexed_at)
            VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(repository_id, path) DO UPDATE SET
              language=excluded.language,
              size_bytes=excluded.size_bytes,
              line_count=excluded.line_count,
              content_hash=excluded.content_hash,
              is_test=excluded.is_test,
              is_generated=excluded.is_generated,
              indexed_at=excluded.indexed_at
            """,
            (
                repository_id,
                record.path,
                record.language,
                record.size_bytes,
                record.line_count,
                record.content_hash,
                int(record.is_test),
                int(record.is_generated),
                now,
            ),
        )
        file_id = conn.execute(
            "SELECT id FROM files WHERE repository_id = ? AND path = ?",
            (repository_id, record.path),
        ).fetchone()["id"]
        conn.execute("DELETE FROM symbols WHERE repository_id = ? AND file_id = ?", (repository_id, file_id))
        conn.execute(
            "DELETE FROM graph_edges WHERE repository_id = ? AND source_kind = 'file' AND source_id = ?",
            (repository_id, file_id),
        )
        for symbol in extract_symbols(text, record.language):
            symbol_count += 1
            conn.execute(
                """
                INSERT INTO symbols(
                  repository_id, file_id, name, qualified_name, kind, language, parent_symbol_id,
                  start_line, end_line, signature_start_line, signature_end_line,
                  body_start_line, body_end_line, content_hash
                )
                VALUES(?, ?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?)
                """,
                (
                    repository_id,
                    file_id,
                    symbol.name,
                    symbol.qualified_name,
                    symbol.kind,
                    symbol.language,
                    symbol.start_line,
                    symbol.end_line,
                    symbol.signature_start_line,
                    symbol.signature_end_line,
                    symbol.body_start_line,
                    symbol.body_end_line,
                    symbol.content_hash,
                ),
            )
        for import_name in extract_imports(text, record.language):
            edge_count += 1
            conn.execute(
                """
                INSERT INTO graph_edges(repository_id, source_kind, source_id, target_kind, target_id, edge_kind, confidence)
                VALUES(?, 'file', ?, 'external', 0, ?, ?)
                """,
                (repository_id, file_id, f"imports:{import_name}", "text_candidate"),
            )

    if not args.force and seen_paths:
        placeholders = ",".join("?" for _ in seen_paths)
        conn.execute(
            f"DELETE FROM files WHERE repository_id = ? AND path NOT IN ({placeholders})",
            (repository_id, *seen_paths),
        )
    conn.commit()
    return {
        "repository": str(root),
        "files_indexed": file_count,
        "symbols_indexed": symbol_count,
        "graph_edges_indexed": edge_count,
        "database": str(db_path(root)),
    }


def stats(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root)
    repository_id = get_repository_id(conn, root)
    files = conn.execute("SELECT COUNT(*) count FROM files WHERE repository_id = ?", (repository_id,)).fetchone()["count"]
    symbols = conn.execute("SELECT COUNT(*) count FROM symbols WHERE repository_id = ?", (repository_id,)).fetchone()["count"]
    languages = [
        dict(row)
        for row in conn.execute(
            "SELECT COALESCE(language, 'unknown') language, COUNT(*) count FROM files WHERE repository_id = ? GROUP BY language ORDER BY count DESC",
            (repository_id,),
        )
    ]
    return {"repository": str(root), "files": files, "symbols": symbols, "languages": languages}


def find_symbols(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root)
    repository_id = get_repository_id(conn, root)
    like = f"%{args.name}%"
    params: list[Any] = [repository_id, like, like]
    filters = ["s.repository_id = ?", "(s.name LIKE ? OR s.qualified_name LIKE ?)"]
    if args.kind:
        filters.append("s.kind = ?")
        params.append(args.kind)
    if args.path:
        filters.append("f.path LIKE ?")
        params.append(f"%{args.path}%")
    rows = conn.execute(
        f"""
        SELECT s.id, s.name, s.qualified_name, s.kind, s.language, f.path,
               s.start_line, s.end_line, s.signature_start_line, s.signature_end_line,
               'heuristic' confidence
        FROM symbols s
        JOIN files f ON f.id = s.file_id
        WHERE {' AND '.join(filters)}
        ORDER BY CASE WHEN s.name = ? THEN 0 ELSE 1 END, f.is_test, f.path, s.start_line
        LIMIT ?
        """,
        (*params, args.name, args.limit),
    ).fetchall()
    return {"symbols": [dict(row) for row in rows]}


def get_symbol_slice(root: Path, row: sqlite3.Row) -> str:
    path = root / row["path"]
    lines = path.read_text(encoding="utf-8", errors="ignore").splitlines()
    return line_range_text(lines, int(row["start_line"]), int(row["end_line"]))


def refs(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root)
    repository_id = get_repository_id(conn, root)
    symbol_row = conn.execute(
        """
        SELECT s.*, f.path FROM symbols s JOIN files f ON f.id = s.file_id
        WHERE s.repository_id = ? AND s.id = ?
        """,
        (repository_id, args.symbol_id),
    ).fetchone()
    if symbol_row is None:
        raise AceError("SYMBOL_NOT_FOUND", f"Symbol not found: {args.symbol_id}")
    name = symbol_row["name"]
    matches: list[dict[str, Any]] = []
    for file_row in conn.execute("SELECT id, path FROM files WHERE repository_id = ? ORDER BY is_test, path", (repository_id,)):
        path = root / file_row["path"]
        try:
            lines = path.read_text(encoding="utf-8", errors="ignore").splitlines()
        except OSError:
            continue
        for line_no, line in enumerate(lines, start=1):
            if len(matches) >= args.limit:
                break
            if re.search(rf"\b{re.escape(name)}\b", line):
                confidence = "definition" if file_row["path"] == symbol_row["path"] and symbol_row["start_line"] == line_no else "text_candidate"
                matches.append(
                    {
                        "path": file_row["path"],
                        "start_line": line_no,
                        "end_line": line_no,
                        "confidence": confidence,
                        "content": line.strip(),
                    }
                )
        if len(matches) >= args.limit:
            break
    return {"symbol": {"id": args.symbol_id, "name": name, "path": symbol_row["path"]}, "references": matches}


def task_terms(task: str) -> list[str]:
    raw = re.findall(r"[A-Za-z_][A-Za-z0-9_]{2,}", task)
    stop = {"the", "and", "for", "with", "that", "this", "fix", "add", "update", "where", "should", "return"}
    return [term for term in dict.fromkeys(raw) if term.lower() not in stop]


def row_snippet(root: Path, row: sqlite3.Row) -> str:
    path = root / row["path"]
    lines = path.read_text(encoding="utf-8", errors="ignore").splitlines()
    return line_range_text(lines, int(row["start_line"]), int(row["end_line"]))


def build_context(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root)
    repository_id = get_repository_id(conn, root)
    terms = task_terms(args.task)
    budget = args.budget
    scored: list[tuple[float, sqlite3.Row, str]] = []
    seen_keys: set[tuple[str, int, int]] = set()

    if terms:
        clauses = []
        params: list[Any] = [repository_id]
        for term in terms:
            clauses.append("(s.name LIKE ? OR s.qualified_name LIKE ? OR f.path LIKE ?)")
            like = f"%{term}%"
            params.extend([like, like, like])
        rows = conn.execute(
            f"""
            SELECT s.id, s.name, s.qualified_name, s.kind, s.language, s.start_line, s.end_line,
                   s.content_hash, f.path, f.is_test, f.content_hash file_hash
            FROM symbols s
            JOIN files f ON f.id = s.file_id
            WHERE s.repository_id = ? AND ({' OR '.join(clauses)})
            ORDER BY f.is_test, f.path, s.start_line
            LIMIT 80
            """,
            params,
        ).fetchall()
        for row in rows:
            score = score_symbol(row, terms)
            scored.append((score, row, "symbol_match"))

    file_rows = find_matching_files(conn, repository_id, terms, args.focus_path)
    for row in file_rows:
        pseudo = make_file_symbol_row(row)
        scored.append((score_file(row, terms), pseudo, "file_match"))

    scored.sort(key=lambda item: item[0], reverse=True)
    primary: list[dict[str, Any]] = []
    related_tests: list[dict[str, Any]] = []
    total_tokens = 0

    for score, row, reason in scored:
        key = (row["path"], int(row["start_line"]), int(row["end_line"]))
        if key in seen_keys:
            continue
        seen_keys.add(key)
        try:
            content = row_snippet(root, row)
        except OSError:
            continue
        tokens = estimate_tokens(content)
        if total_tokens + tokens > budget:
            continue
        item = {
            "path": row["path"],
            "start_line": row["start_line"],
            "end_line": row["end_line"],
            "kind": row["kind"],
            "symbol": row["name"],
            "confidence": "heuristic",
            "reason": reason,
            "score": round(score, 3),
            "estimated_tokens": tokens,
            "content_hash": row["content_hash"],
            "content": content,
        }
        if row["is_test"]:
            related_tests.append(item)
        else:
            primary.append(item)
        total_tokens += tokens

    if not related_tests:
        related_tests = collect_related_tests(conn, root, repository_id, terms, budget - total_tokens)
        total_tokens += sum(item["estimated_tokens"] for item in related_tests)

    edit_scope = sorted({item["path"] for item in primary + related_tests})
    avoid = collect_avoid_hints(conn, repository_id, terms, set(edit_scope))
    bundle = {
        "task": args.task,
        "task_id": stable_task_id(args.task),
        "budget": {"requested_tokens": budget, "estimated_tokens": total_tokens, "trimmed": total_tokens >= budget},
        "interpretation": {"intent": infer_intent(args.task), "keywords": terms, "candidate_symbols": [item["symbol"] for item in primary[:8]]},
        "primary_evidence": primary,
        "related_tests": related_tests,
        "graph_hints": [],
        "session_facts": valid_session_facts(conn, repository_id, stable_task_id(args.task), args.memory_budget),
        "suggested_edit_scope": edit_scope,
        "avoid_unless_needed": avoid,
        "open_questions": [] if primary else ["No strong implementation evidence found. Try a narrower task or focus path."],
    }
    return bundle


def stable_task_id(task: str) -> str:
    digest = hashlib.sha1(task.encode("utf-8")).hexdigest()[:12]
    return f"task-{digest}"


def infer_intent(task: str) -> str:
    lowered = task.lower()
    if any(word in lowered for word in ("fix", "bug", "fail", "error")):
        return "bugfix"
    if any(word in lowered for word in ("add", "create", "implement")):
        return "feature"
    if any(word in lowered for word in ("refactor", "cleanup")):
        return "refactor"
    return "investigation"


def score_symbol(row: sqlite3.Row, terms: list[str]) -> float:
    name = str(row["name"]).lower()
    path = str(row["path"]).lower()
    score = 0.0
    for term in terms:
        term_l = term.lower()
        if name == term_l:
            score += 4.0
        elif term_l in name:
            score += 2.0
        if term_l in path:
            score += 1.0
    if row["is_test"]:
        score -= 0.5
    if row["kind"] in {"function", "method", "class", "struct", "interface", "trait"}:
        score += 0.5
    return score


def score_file(row: sqlite3.Row, terms: list[str]) -> float:
    path = str(row["path"]).lower()
    score = sum(1.0 for term in terms if term.lower() in path)
    if row["is_test"]:
        score -= 0.25
    return score


def find_matching_files(conn: sqlite3.Connection, repository_id: int, terms: list[str], focus_path: str | None) -> list[sqlite3.Row]:
    filters = ["repository_id = ?"]
    params: list[Any] = [repository_id]
    if terms:
        clauses = []
        for term in terms:
            clauses.append("path LIKE ?")
            params.append(f"%{term}%")
        filters.append("(" + " OR ".join(clauses) + ")")
    if focus_path:
        filters.append("path LIKE ?")
        params.append(f"%{focus_path}%")
    return conn.execute(
        f"""
        SELECT id, path, language, is_test, content_hash, line_count
        FROM files
        WHERE {' AND '.join(filters)}
        ORDER BY is_test, line_count ASC
        LIMIT 40
        """,
        params,
    ).fetchall()


class RowDict(dict):
    def __getitem__(self, key: str) -> Any:
        return dict.__getitem__(self, key)


def make_file_symbol_row(row: sqlite3.Row) -> RowDict:
    end_line = min(int(row["line_count"]), 160)
    return RowDict(
        {
            "id": f"file:{row['id']}",
            "name": Path(row["path"]).stem,
            "qualified_name": Path(row["path"]).stem,
            "kind": "file_slice",
            "language": row["language"] or "unknown",
            "start_line": 1,
            "end_line": end_line,
            "content_hash": row["content_hash"],
            "path": row["path"],
            "is_test": row["is_test"],
        }
    )


def collect_related_tests(conn: sqlite3.Connection, root: Path, repository_id: int, terms: list[str], remaining_budget: int) -> list[dict[str, Any]]:
    if remaining_budget <= 0:
        return []
    clauses = ["is_test = 1", "repository_id = ?"]
    params: list[Any] = [repository_id]
    if terms:
        term_clauses = []
        for term in terms:
            term_clauses.append("path LIKE ?")
            params.append(f"%{term}%")
        clauses.append("(" + " OR ".join(term_clauses) + ")")
    rows = conn.execute(
        f"SELECT id, path, language, line_count, content_hash, is_test FROM files WHERE {' AND '.join(clauses)} ORDER BY line_count ASC LIMIT 10",
        params,
    ).fetchall()
    items: list[dict[str, Any]] = []
    used = 0
    for row in rows:
        pseudo = make_file_symbol_row(row)
        content = row_snippet(root, pseudo)
        tokens = estimate_tokens(content)
        if used + tokens > remaining_budget:
            continue
        items.append(
            {
                "path": row["path"],
                "start_line": 1,
                "end_line": pseudo["end_line"],
                "kind": "test_file_slice",
                "symbol": Path(row["path"]).stem,
                "confidence": "heuristic",
                "reason": "test path matched task terms",
                "score": 1.0,
                "estimated_tokens": tokens,
                "content_hash": row["content_hash"],
                "content": content,
            }
        )
        used += tokens
    return items


def collect_avoid_hints(conn: sqlite3.Connection, repository_id: int, terms: list[str], selected_paths: set[str]) -> list[dict[str, str]]:
    if not terms:
        return []
    params: list[Any] = [repository_id]
    clauses = []
    for term in terms:
        clauses.append("path LIKE ?")
        params.append(f"%{term}%")
    rows = conn.execute(
        f"SELECT path FROM files WHERE repository_id = ? AND ({' OR '.join(clauses)}) ORDER BY path LIMIT 20",
        params,
    ).fetchall()
    hints = []
    for row in rows:
        path = row["path"]
        if path not in selected_paths:
            hints.append({"path": path, "reason": "weak path-only match; no selected symbol evidence"})
    return hints[:10]


def valid_session_facts(conn: sqlite3.Connection, repository_id: int, task_id: str, budget: int) -> list[dict[str, Any]]:
    rows = conn.execute(
        """
        SELECT fact, fact_type, confidence, evidence_json, status
        FROM session_facts
        WHERE repository_id = ? AND status = 'valid' AND (task_id = ? OR task_id = '*')
        ORDER BY updated_at DESC
        LIMIT 20
        """,
        (repository_id, task_id),
    ).fetchall()
    facts: list[dict[str, Any]] = []
    used = 0
    for row in rows:
        tokens = estimate_tokens(row["fact"])
        if used + tokens > budget:
            break
        facts.append(
            {
                "fact": row["fact"],
                "fact_type": row["fact_type"],
                "confidence": row["confidence"],
                "evidence": json.loads(row["evidence_json"]),
                "status": row["status"],
            }
        )
        used += tokens
    return facts


def repo_map(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root)
    repository_id = get_repository_id(conn, root)
    rows = conn.execute(
        """
        SELECT f.path, f.language, f.is_test, f.line_count, COUNT(s.id) symbol_count
        FROM files f
        LEFT JOIN symbols s ON s.file_id = f.id
        WHERE f.repository_id = ?
        GROUP BY f.id
        ORDER BY f.is_test, symbol_count DESC, f.path
        LIMIT 200
        """,
        (repository_id,),
    ).fetchall()
    items: list[dict[str, Any]] = []
    used = 0
    for row in rows:
        text = f"{row['path']} ({row['language'] or 'unknown'}, {row['line_count']} lines, {row['symbol_count']} symbols)"
        tokens = estimate_tokens(text)
        if used + tokens > args.budget:
            break
        items.append(dict(row))
        used += tokens
    return {"repository": str(root), "estimated_tokens": used, "files": items}


def summarize_test(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root, create=True)
    init_schema(conn)
    repository_id = get_repository_id(conn, root)
    if not args.command:
        raise AceError("COMMAND_FAILED", "No command provided for test-summary")
    logs_dir = state_dir(root) / "logs"
    logs_dir.mkdir(parents=True, exist_ok=True)
    started = datetime.now(timezone.utc).strftime("%Y%m%d%H%M%S")
    raw_path = logs_dir / f"command-{started}.log"
    try:
        proc = subprocess.run(
            args.command,
            cwd=root,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=args.timeout,
            check=False,
        )
        output = proc.stdout or ""
        exit_code = proc.returncode
    except subprocess.TimeoutExpired as exc:
        output = (exc.stdout or "") if isinstance(exc.stdout, str) else ""
        output += f"\nCommand timed out after {args.timeout} seconds."
        exit_code = 124
    raw_path.write_text(output, encoding="utf-8")
    summary = compress_log(args.command, exit_code, output, args.max_tokens)
    conn.execute(
        """
        INSERT INTO command_runs(repository_id, command, exit_code, status, raw_log_path, summary_json, created_at)
        VALUES(?, ?, ?, ?, ?, ?, ?)
        """,
        (repository_id, " ".join(args.command), exit_code, summary["status"], str(raw_path), json.dumps(summary), utc_now()),
    )
    conn.commit()
    summary["raw_log_path"] = str(raw_path)
    return summary


def compress_log(command: list[str], exit_code: int, output: str, max_tokens: int) -> dict[str, Any]:
    lines = output.splitlines()
    failures = extract_failures(lines)
    errors = extract_error_locations(lines)
    status = "passed" if exit_code == 0 else "failed"
    selected_lines: list[str] = []
    for line in lines:
        lowered = line.lower()
        if any(marker in lowered for marker in ("error", "failed", "failure", "assert", "panic", "expected", "actual")):
            selected_lines.append(line.strip())
        if estimate_tokens("\n".join(selected_lines)) >= max_tokens:
            break
    return {
        "command": " ".join(command),
        "status": status,
        "exit_code": exit_code,
        "failures": failures,
        "locations": errors,
        "summary_lines": selected_lines[:80],
        "estimated_tokens": estimate_tokens("\n".join(selected_lines)),
    }


def extract_failures(lines: list[str]) -> list[dict[str, Any]]:
    failures: list[dict[str, Any]] = []
    patterns = [
        re.compile(r"----\s+(.+?)\s+stdout\s+----"),
        re.compile(r"FAILED\s+(.+)$"),
        re.compile(r"FAIL:\s+(.+)$"),
        re.compile(r"FAILED\s+tests?[/:\w.-]*::([A-Za-z0-9_:-]+)"),
    ]
    for idx, line in enumerate(lines):
        for pattern in patterns:
            match = pattern.search(line)
            if match:
                context = "\n".join(lines[idx : min(len(lines), idx + 8)])
                failures.append({"name": match.group(1).strip(), "context": context})
                break
    return failures[:20]


def extract_error_locations(lines: list[str]) -> list[dict[str, Any]]:
    locations: list[dict[str, Any]] = []
    pattern = re.compile(r"(?P<path>(?:[A-Za-z]:)?[./]?[A-Za-z0-9_./\\-]+\.[A-Za-z0-9]+)[:(](?P<line>\d+)")
    for line in lines:
        for match in pattern.finditer(line):
            locations.append({"path": match.group("path"), "line": int(match.group("line")), "content": line.strip()})
            if len(locations) >= 50:
                return locations
    return locations


def record_fact(args: argparse.Namespace) -> dict[str, Any]:
    root = repo_root(args.repo)
    conn = connect(root)
    repository_id = get_repository_id(conn, root)
    now = utc_now()
    conn.execute(
        """
        INSERT INTO session_facts(repository_id, task_id, fact_type, fact, confidence, evidence_json, invalidation_json, status, created_at, updated_at)
        VALUES(?, ?, ?, ?, ?, ?, ?, 'valid', ?, ?)
        """,
        (
            repository_id,
            args.task_id,
            args.fact_type,
            args.fact,
            args.confidence,
            json.dumps(args.evidence or []),
            json.dumps({"rules": ["file_hash_change"]}),
            now,
            now,
        ),
    )
    conn.commit()
    return {"recorded": True, "task_id": args.task_id, "fact": args.fact}


def mcp_server(args: argparse.Namespace) -> None:
    root = repo_root(args.repo)
    for line in sys.stdin:
        try:
            request = json.loads(line)
            tool = request.get("tool")
            arguments = request.get("arguments") or {}
            arguments.setdefault("repo", str(root))
            result = dispatch_tool(tool, arguments)
            print(json.dumps({"ok": True, "result": result}, ensure_ascii=False), flush=True)
        except AceError as exc:
            print(json.dumps({"ok": False, **exc.as_json()}, ensure_ascii=False), flush=True)
        except Exception as exc:  # noqa: BLE001 - MCP stub should never crash on one bad request.
            print(json.dumps({"ok": False, "error": {"code": "INTERNAL_ERROR", "message": str(exc)}}, ensure_ascii=False), flush=True)


def dispatch_tool(tool: str, arguments: dict[str, Any]) -> dict[str, Any]:
    if tool == "get_repo_map":
        return repo_map(namespace_from(arguments, budget=arguments.get("token_budget", 2000)))
    if tool == "find_symbol":
        return find_symbols(namespace_from(arguments, name=arguments["name"], kind=arguments.get("kind"), path=arguments.get("path_hint"), limit=arguments.get("limit", 20)))
    if tool == "find_references":
        return refs(namespace_from(arguments, symbol_id=int(arguments["symbol_id"]), limit=arguments.get("limit", 50)))
    if tool == "build_context_bundle":
        return build_context(namespace_from(arguments, task=arguments["task"], budget=arguments.get("token_budget", 12000), focus_path=arguments.get("focus_path"), memory_budget=arguments.get("memory_budget", 2000)))
    raise AceError("TOOL_NOT_FOUND", f"Unsupported MCP tool: {tool}")


def namespace_from(arguments: dict[str, Any], **defaults: Any) -> argparse.Namespace:
    merged = dict(arguments)
    merged.update(defaults)
    return argparse.Namespace(**merged)


def print_result(payload: dict[str, Any], output_format: str = "json") -> None:
    if output_format == "json":
        print(json.dumps(payload, ensure_ascii=False, indent=2))
        return
    if "primary_evidence" in payload:
        print_context_markdown(payload)
        return
    print(json.dumps(payload, ensure_ascii=False, indent=2))


def print_context_markdown(bundle: dict[str, Any]) -> None:
    print(f"# Context Bundle\n\nTask: {bundle['task']}\n")
    print(f"Estimated tokens: {bundle['budget']['estimated_tokens']} / {bundle['budget']['requested_tokens']}\n")
    print("## Primary Evidence")
    for item in bundle["primary_evidence"]:
        print(f"- {item['path']}:{item['start_line']} {item['symbol']} ({item['kind']}, {item['confidence']})")
    print("\n## Related Tests")
    for item in bundle["related_tests"]:
        print(f"- {item['path']}:{item['start_line']} ({item['reason']})")
    print("\n## Suggested Edit Scope")
    for path in bundle["suggested_edit_scope"]:
        print(f"- {path}")
    if bundle["open_questions"]:
        print("\n## Open Questions")
        for question in bundle["open_questions"]:
            print(f"- {question}")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="ace", description="Agent Context Engine")
    parser.add_argument("--repo", default=None, help="Repository root. Defaults to current directory.")
    sub = parser.add_subparsers(dest="command_name", required=True)

    index_parser = sub.add_parser("index", help="Build or refresh repository index")
    index_parser.add_argument("--force", action="store_true", help="Allow stale rows to be replaced during full scan")
    index_parser.add_argument("--language", help="Comma-separated language filter")
    index_parser.set_defaults(func=index_repo)

    stats_parser = sub.add_parser("stats", help="Show index statistics")
    stats_parser.set_defaults(func=stats)

    map_parser = sub.add_parser("map", help="Show compact repository map")
    map_parser.add_argument("--budget", type=int, default=2000)
    map_parser.set_defaults(func=repo_map)

    find_parser = sub.add_parser("find-symbol", help="Find symbols by name")
    find_parser.add_argument("name")
    find_parser.add_argument("--kind")
    find_parser.add_argument("--path")
    find_parser.add_argument("--limit", type=int, default=20)
    find_parser.set_defaults(func=find_symbols)

    refs_parser = sub.add_parser("refs", help="Find references for a symbol id")
    refs_parser.add_argument("symbol_id", type=int)
    refs_parser.add_argument("--limit", type=int, default=50)
    refs_parser.set_defaults(func=refs)

    context_parser = sub.add_parser("context", help="Build a token-bounded context bundle")
    context_parser.add_argument("task")
    context_parser.add_argument("--budget", type=int, default=12000)
    context_parser.add_argument("--memory-budget", type=int, default=2000)
    context_parser.add_argument("--focus-path")
    context_parser.add_argument("--format", choices=["json", "markdown"], default="json")
    context_parser.set_defaults(func=build_context)

    test_parser = sub.add_parser("test-summary", help="Run a command and summarize noisy output")
    test_parser.add_argument("--timeout", type=int, default=120)
    test_parser.add_argument("--max-tokens", type=int, default=4000)
    test_parser.add_argument("command", nargs=argparse.REMAINDER)
    test_parser.set_defaults(func=summarize_test)

    fact_parser = sub.add_parser("record-fact", help="Record an evidence-backed session fact")
    fact_parser.add_argument("task_id")
    fact_parser.add_argument("fact")
    fact_parser.add_argument("--fact-type", default="source_fact")
    fact_parser.add_argument("--confidence", type=float, default=0.8)
    fact_parser.add_argument("--evidence", nargs="*")
    fact_parser.set_defaults(func=record_fact)

    mcp_parser = sub.add_parser("mcp", help="Start JSON-lines MCP-compatible tool server stub")
    mcp_parser.set_defaults(func=lambda args: mcp_server(args))

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        result = args.func(args)
        if result is not None:
            print_result(result, getattr(args, "format", "json"))
        return 0
    except AceError as exc:
        print(json.dumps(exc.as_json(), ensure_ascii=False, indent=2), file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())

