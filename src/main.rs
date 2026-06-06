use anyhow::{anyhow, Context, Result};
use clap::{Args, Parser, Subcommand};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use tree_sitter::{Node, Parser as TreeParser};
use walkdir::{DirEntry, WalkDir};

const DEFAULT_BUDGET: usize = 12_000;
const EMBED_DIMS: usize = 128;

#[derive(Parser)]
#[command(name = "ace", version, about = "Agent Context Engine")]
struct Cli {
    #[arg(long, global = true)]
    repo: Option<PathBuf>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Index(IndexArgs),
    Stats,
    Map(MapArgs),
    FindSymbol(FindSymbolArgs),
    Refs(RefsArgs),
    Context(ContextArgs),
    Structural(StructuralArgs),
    EmbedSearch(EmbedSearchArgs),
    TestSummary(TestSummaryArgs),
    RecordFact(RecordFactArgs),
    Memory(MemoryArgs),
    Lsp(LspArgs),
    Mcp,
}

#[derive(Args)]
struct IndexArgs {
    #[arg(long)]
    language: Option<String>,
    #[arg(long)]
    force: bool,
}

#[derive(Args)]
struct MapArgs {
    #[arg(long, default_value_t = 2_000)]
    budget: usize,
}

#[derive(Args)]
struct FindSymbolArgs {
    name: String,
    #[arg(long)]
    kind: Option<String>,
    #[arg(long)]
    path: Option<String>,
    #[arg(long, default_value_t = 20)]
    limit: usize,
}

#[derive(Args)]
struct RefsArgs {
    symbol_id: i64,
    #[arg(long)]
    lsp_server: Option<String>,
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

#[derive(Args)]
struct ContextArgs {
    task: String,
    #[arg(long, default_value_t = DEFAULT_BUDGET)]
    budget: usize,
    #[arg(long)]
    focus_path: Option<String>,
    #[arg(long, default_value = "json")]
    format: String,
}

#[derive(Args)]
struct StructuralArgs {
    pattern: String,
    #[arg(long)]
    language: Option<String>,
    #[arg(long)]
    path: Option<String>,
    #[arg(long, default_value_t = 50)]
    limit: usize,
}

#[derive(Args)]
struct EmbedSearchArgs {
    query: String,
    #[arg(long, default_value_t = 10)]
    limit: usize,
}

#[derive(Args)]
struct TestSummaryArgs {
    #[arg(long, default_value_t = 120)]
    timeout: u64,
    #[arg(last = true, required = true)]
    command: Vec<String>,
}

#[derive(Args)]
struct RecordFactArgs {
    task_id: String,
    fact: String,
    #[arg(long, default_value = "source_fact")]
    fact_type: String,
    #[arg(long, default_value_t = 0.8)]
    confidence: f64,
    #[arg(long)]
    evidence: Vec<String>,
}

#[derive(Args)]
struct MemoryArgs {
    #[command(subcommand)]
    command: MemoryCommand,
}

#[derive(Subcommand)]
enum MemoryCommand {
    List {
        #[arg(long)]
        task_id: Option<String>,
    },
    Invalidate,
}

#[derive(Args)]
struct LspArgs {
    #[command(subcommand)]
    command: LspCommand,
}

#[derive(Subcommand)]
enum LspCommand {
    WorkspaceSymbol {
        #[arg(long)]
        server: String,
        #[arg(long)]
        query: String,
    },
    Definition {
        #[arg(long)]
        server: String,
        #[arg(long)]
        file: String,
        #[arg(long)]
        line: u32,
        #[arg(long)]
        character: u32,
    },
    References {
        #[arg(long)]
        server: String,
        #[arg(long)]
        file: String,
        #[arg(long)]
        line: u32,
        #[arg(long)]
        character: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileInfo {
    id: Option<i64>,
    path: String,
    language: Option<String>,
    size_bytes: u64,
    line_count: usize,
    content_hash: String,
    is_test: bool,
    is_generated: bool,
    package_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Symbol {
    id: Option<i64>,
    file_id: Option<i64>,
    path: String,
    name: String,
    qualified_name: Option<String>,
    kind: String,
    language: String,
    parent_name: Option<String>,
    start_line: usize,
    end_line: usize,
    signature_start_line: usize,
    signature_end_line: usize,
    content_hash: String,
    confidence: String,
}

#[derive(Debug, Clone, Serialize)]
struct EvidenceItem {
    path: String,
    start_line: usize,
    end_line: usize,
    kind: String,
    symbol: String,
    confidence: String,
    reason: String,
    score: f64,
    estimated_tokens: usize,
    content_hash: String,
    content: String,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = repo_root(cli.repo)?;
    match cli.command {
        Commands::Index(args) => print_json(&index_repo(&root, args)?),
        Commands::Stats => print_json(&stats(&root)?),
        Commands::Map(args) => print_json(&repo_map(&root, args.budget)?),
        Commands::FindSymbol(args) => print_json(&find_symbols(&root, args)?),
        Commands::Refs(args) => print_json(&refs(&root, args)?),
        Commands::Context(args) => {
            let format = args.format.clone();
            let bundle = build_context(&root, args)?;
            if format == "markdown" {
                print_context_markdown(&bundle);
            } else {
                print_json(&bundle);
            }
        }
        Commands::Structural(args) => print_json(&structural_search(&root, args)?),
        Commands::EmbedSearch(args) => print_json(&embed_search(&root, args)?),
        Commands::TestSummary(args) => print_json(&test_summary(&root, args)?),
        Commands::RecordFact(args) => print_json(&record_fact(&root, args)?),
        Commands::Memory(args) => print_json(&memory(&root, args)?),
        Commands::Lsp(args) => print_json(&lsp_command(&root, args)?),
        Commands::Mcp => run_mcp(&root)?,
    }
    Ok(())
}

fn repo_root(repo: Option<PathBuf>) -> Result<PathBuf> {
    let root = repo.unwrap_or(std::env::current_dir()?).canonicalize()?;
    if !root.exists() {
        return Err(anyhow!(
            "repository path does not exist: {}",
            root.display()
        ));
    }
    Ok(root)
}

fn state_dir(root: &Path) -> PathBuf {
    root.join(".ace")
}

fn db_path(root: &Path) -> PathBuf {
    state_dir(root).join("index.sqlite")
}

fn connect(root: &Path) -> Result<Connection> {
    fs::create_dir_all(state_dir(root))?;
    let conn = Connection::open(db_path(root))?;
    init_schema(&conn)?;
    Ok(conn)
}

fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS repositories (
          id INTEGER PRIMARY KEY,
          root_path TEXT NOT NULL UNIQUE,
          config_hash TEXT,
          branch TEXT,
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
          package_name TEXT,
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
          parent_name TEXT,
          start_line INTEGER NOT NULL,
          end_line INTEGER NOT NULL,
          signature_start_line INTEGER,
          signature_end_line INTEGER,
          body_start_line INTEGER,
          body_end_line INTEGER,
          content_hash TEXT NOT NULL,
          confidence TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_symbols_name ON symbols(repository_id, name);
        CREATE INDEX IF NOT EXISTS idx_symbols_qualified_name ON symbols(repository_id, qualified_name);
        CREATE INDEX IF NOT EXISTS idx_symbols_file ON symbols(file_id);

        CREATE TABLE IF NOT EXISTS symbol_references (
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

        CREATE TABLE IF NOT EXISTS graph_edges (
          id INTEGER PRIMARY KEY,
          repository_id INTEGER NOT NULL,
          source_kind TEXT NOT NULL,
          source_id INTEGER NOT NULL,
          target_kind TEXT NOT NULL,
          target_id INTEGER NOT NULL,
          edge_kind TEXT NOT NULL,
          confidence TEXT NOT NULL,
          label TEXT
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

        CREATE TABLE IF NOT EXISTS embeddings (
          id INTEGER PRIMARY KEY,
          repository_id INTEGER NOT NULL,
          entity_kind TEXT NOT NULL,
          entity_id INTEGER NOT NULL,
          text_hash TEXT NOT NULL,
          vector_json TEXT NOT NULL,
          updated_at TEXT NOT NULL,
          UNIQUE(repository_id, entity_kind, entity_id)
        );
        ",
    )?;
    apply_schema_migrations(conn)?;
    Ok(())
}

fn apply_schema_migrations(conn: &Connection) -> Result<()> {
    let migrations = [
        "ALTER TABLE repositories ADD COLUMN branch TEXT",
        "ALTER TABLE files ADD COLUMN package_name TEXT",
        "ALTER TABLE symbols ADD COLUMN parent_name TEXT",
        "ALTER TABLE symbols ADD COLUMN confidence TEXT NOT NULL DEFAULT 'legacy'",
        "ALTER TABLE graph_edges ADD COLUMN label TEXT",
    ];
    for migration in migrations {
        let _ = conn.execute(migration, []);
    }
    Ok(())
}

fn repository_id(conn: &Connection, root: &Path) -> Result<i64> {
    let now = now_string();
    let branch = current_branch(root).unwrap_or_else(|| "unknown".to_string());
    conn.execute(
        "INSERT INTO repositories(root_path, config_hash, branch, indexed_at)
         VALUES(?1, 'default', ?2, ?3)
         ON CONFLICT(root_path) DO UPDATE SET branch=excluded.branch, indexed_at=excluded.indexed_at",
        params![root.to_string_lossy(), branch, now],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM repositories WHERE root_path = ?1",
        params![root.to_string_lossy()],
        |row| row.get(0),
    )?)
}

fn now_string() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string()
}

fn current_branch(root: &Path) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("rev-parse")
        .arg("--abbrev-ref")
        .arg("HEAD")
        .output()
        .ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        None
    }
}

fn index_repo(root: &Path, args: IndexArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let language_filter: Option<HashSet<String>> = args
        .language
        .map(|s| s.split(',').map(|v| v.trim().to_string()).collect());
    let mut seen = HashSet::new();
    let mut files_indexed = 0usize;
    let mut symbols_indexed = 0usize;

    let mut package_by_file = HashMap::new();

    for entry in WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| !is_ignored_entry(root, e))
    {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let rel = rel_path(root, path)?;
        if is_ignored_path(&rel) {
            continue;
        }
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(_) => continue,
        };
        if bytes.len() > 1_048_576 || bytes.iter().take(4096).any(|b| *b == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).to_string();
        let language = detect_language(&rel, &text);
        if let Some(filter) = &language_filter {
            if !language.as_ref().is_some_and(|l| filter.contains(l)) {
                continue;
            }
        }
        let info = FileInfo {
            id: None,
            path: rel.clone(),
            language: language.clone(),
            size_bytes: bytes.len() as u64,
            line_count: text.lines().count(),
            content_hash: hash_text(&text),
            is_test: is_test_file(&rel, language.as_deref()),
            is_generated: false,
            package_name: declared_package(&text, language.as_deref()),
        };
        package_by_file.insert(rel.clone(), info.package_name.clone());
        seen.insert(rel.clone());
        files_indexed += 1;
        let file_id = upsert_file(&conn, repo_id, &info)?;
        conn.execute(
            "DELETE FROM symbols WHERE repository_id = ?1 AND file_id = ?2",
            params![repo_id, file_id],
        )?;
        conn.execute(
            "DELETE FROM graph_edges WHERE repository_id = ?1 AND source_kind = 'file' AND source_id = ?2",
            params![repo_id, file_id],
        )?;
        conn.execute(
            "DELETE FROM embeddings WHERE repository_id = ?1 AND entity_kind = 'file' AND entity_id = ?2",
            params![repo_id, file_id],
        )?;

        let symbols = extract_symbols(&rel, &text, language.as_deref());
        for symbol in symbols {
            let sid = insert_symbol(&conn, repo_id, file_id, &symbol)?;
            let snippet = slice_lines(&text, symbol.start_line, symbol.end_line);
            upsert_embedding(&conn, repo_id, "symbol", sid, &snippet)?;
            symbols_indexed += 1;
        }
        upsert_embedding(
            &conn,
            repo_id,
            "file",
            file_id,
            &format!("{}\n{}", rel, text),
        )?;
        for import in extract_imports(&text, language.as_deref()) {
            conn.execute(
                "INSERT INTO graph_edges(repository_id, source_kind, source_id, target_kind, target_id, edge_kind, confidence, label)
                 VALUES(?1, 'file', ?2, 'unresolved_import', 0, 'imports', 'text_candidate', ?3)",
                params![repo_id, file_id, import],
            )?;
        }
    }

    resolve_import_graph(&conn, repo_id, root, &package_by_file)?;
    invalidate_stale_facts(&conn, repo_id, root)?;

    if !args.force && !seen.is_empty() {
        let existing: Vec<String> = conn
            .prepare("SELECT path FROM files WHERE repository_id = ?1")?
            .query_map(params![repo_id], |row| row.get(0))?
            .filter_map(Result::ok)
            .collect();
        for path in existing {
            if !seen.contains(&path) {
                conn.execute(
                    "DELETE FROM files WHERE repository_id = ?1 AND path = ?2",
                    params![repo_id, path],
                )?;
            }
        }
    }

    Ok(json!({
        "repository": root,
        "files_indexed": files_indexed,
        "symbols_indexed": symbols_indexed,
        "database": db_path(root)
    }))
}

fn rel_path(root: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)?
        .to_string_lossy()
        .replace('\\', "/"))
}

fn is_ignored_entry(root: &Path, entry: &DirEntry) -> bool {
    rel_path(root, entry.path()).map_or(false, |p| is_ignored_path(&p))
}

fn is_ignored_path(rel: &str) -> bool {
    let ignored_dirs = [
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
    ];
    let ignored_suffixes = [
        ".lock", ".min.js", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".pdf", ".zip", ".tar",
        ".gz", ".wasm", ".class", ".o", ".a", ".so", ".dylib", ".dll",
    ];
    rel.split('/').any(|p| ignored_dirs.contains(&p))
        || ignored_suffixes.iter().any(|s| rel.ends_with(s))
}

fn detect_language(rel: &str, text: &str) -> Option<String> {
    let lower = rel.to_ascii_lowercase();
    let lang = if lower.ends_with(".rs") {
        "rust"
    } else if lower.ends_with(".ts") || lower.ends_with(".tsx") {
        "typescript"
    } else if lower.ends_with(".js") || lower.ends_with(".jsx") {
        "javascript"
    } else if lower.ends_with(".py")
        || text.starts_with("#!") && text.lines().next().unwrap_or("").contains("python")
    {
        "python"
    } else if lower.ends_with(".go") {
        "go"
    } else if lower.ends_with(".java") {
        "java"
    } else if lower.ends_with(".kt") || lower.ends_with(".kts") {
        "kotlin"
    } else if lower.ends_with("androidmanifest.xml")
        || lower.contains("/res/") && lower.ends_with(".xml")
    {
        "android_xml"
    } else {
        return None;
    };
    Some(lang.to_string())
}

fn is_test_file(rel: &str, language: Option<&str>) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.contains("/test")
        || lower.starts_with("test")
        || matches!(language, Some("rust"))
            && (lower.ends_with("_test.rs") || lower.contains("/tests/"))
        || matches!(language, Some("typescript") | Some("javascript"))
            && (lower.contains(".test.") || lower.contains(".spec."))
        || matches!(language, Some("python"))
            && (Path::new(&lower)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .starts_with("test_")
                || lower.ends_with("_test.py"))
        || matches!(language, Some("go")) && lower.ends_with("_test.go")
        || matches!(language, Some("java") | Some("kotlin"))
            && (lower.contains("/test/")
                || lower.ends_with("test.java")
                || lower.ends_with("test.kt"))
}

fn hash_text(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    format!("sha256:{:x}", h.finalize())
}

fn upsert_file(conn: &Connection, repo_id: i64, info: &FileInfo) -> Result<i64> {
    conn.execute(
        "INSERT INTO files(repository_id, path, language, size_bytes, line_count, content_hash, is_test, is_generated, package_name, indexed_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(repository_id, path) DO UPDATE SET
           language=excluded.language,
           size_bytes=excluded.size_bytes,
           line_count=excluded.line_count,
           content_hash=excluded.content_hash,
           is_test=excluded.is_test,
           is_generated=excluded.is_generated,
           package_name=excluded.package_name,
           indexed_at=excluded.indexed_at",
        params![
            repo_id,
            info.path,
            info.language,
            info.size_bytes,
            info.line_count as i64,
            info.content_hash,
            info.is_test as i64,
            info.is_generated as i64,
            info.package_name,
            now_string()
        ],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM files WHERE repository_id = ?1 AND path = ?2",
        params![repo_id, info.path],
        |row| row.get(0),
    )?)
}

fn insert_symbol(conn: &Connection, repo_id: i64, file_id: i64, symbol: &Symbol) -> Result<i64> {
    conn.execute(
        "INSERT INTO symbols(repository_id, file_id, name, qualified_name, kind, language, parent_name,
          start_line, end_line, signature_start_line, signature_end_line, body_start_line, body_end_line, content_hash, confidence)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            repo_id,
            file_id,
            symbol.name,
            symbol.qualified_name,
            symbol.kind,
            symbol.language,
            symbol.parent_name,
            symbol.start_line as i64,
            symbol.end_line as i64,
            symbol.signature_start_line as i64,
            symbol.signature_end_line as i64,
            symbol.start_line as i64,
            symbol.end_line as i64,
            symbol.content_hash,
            symbol.confidence
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn extract_symbols(path: &str, text: &str, language: Option<&str>) -> Vec<Symbol> {
    let Some(language) = language else {
        return vec![];
    };
    if matches!(language, "rust" | "java" | "kotlin") {
        if let Ok(symbols) = extract_symbols_tree_sitter(path, text, language) {
            return symbols;
        }
    }
    extract_symbols_structural(path, text, language)
}

fn extract_symbols_tree_sitter(path: &str, text: &str, language: &str) -> Result<Vec<Symbol>> {
    let mut parser = TreeParser::new();
    match language {
        "rust" => parser
            .set_language(&tree_sitter_rust::language())
            .map_err(|err| anyhow!("failed to load Rust grammar: {err}"))?,
        "java" => parser
            .set_language(&tree_sitter_java::language())
            .map_err(|err| anyhow!("failed to load Java grammar: {err}"))?,
        "kotlin" => parser
            .set_language(&tree_sitter_kotlin::language())
            .map_err(|err| anyhow!("failed to load Kotlin grammar: {err}"))?,
        _ => return Err(anyhow!("unsupported tree-sitter language: {language}")),
    }
    let tree = parser
        .parse(text, None)
        .ok_or_else(|| anyhow!("tree-sitter parse returned no tree"))?;
    let mut symbols = Vec::new();
    walk_tree_sitter(path, text, language, tree.root_node(), None, &mut symbols);
    Ok(symbols)
}

fn walk_tree_sitter(
    path: &str,
    text: &str,
    language: &str,
    node: Node<'_>,
    parent_name: Option<String>,
    symbols: &mut Vec<Symbol>,
) {
    let mut next_parent = parent_name.clone();
    if let Some((kind, name)) = tree_sitter_symbol(node, text, language) {
        let start_line = node.start_position().row + 1;
        let end_line = node.end_position().row.max(node.start_position().row) + 1;
        let snippet = slice_lines(text, start_line, end_line);
        let qualified_name = parent_name
            .as_ref()
            .map(|p| format!("{p}.{name}"))
            .or_else(|| Some(name.clone()));
        let kind = if is_test_symbol(&name, &snippet, language) {
            "test".to_string()
        } else {
            kind
        };
        let is_container = matches!(
            kind.as_str(),
            "class" | "struct" | "interface" | "trait" | "enum" | "object"
        );
        if is_container {
            next_parent = Some(name.clone());
        }
        symbols.push(Symbol {
            id: None,
            file_id: None,
            path: path.to_string(),
            name,
            qualified_name,
            kind,
            language: language.to_string(),
            parent_name,
            start_line,
            end_line,
            signature_start_line: start_line,
            signature_end_line: start_line,
            content_hash: hash_text(&snippet),
            confidence: "tree_sitter".to_string(),
        });
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_tree_sitter(path, text, language, child, next_parent.clone(), symbols);
    }
}

fn tree_sitter_symbol(node: Node<'_>, text: &str, language: &str) -> Option<(String, String)> {
    let kind = match (language, node.kind()) {
        ("rust", "function_item") => "function",
        ("rust", "struct_item") => "struct",
        ("rust", "enum_item") => "enum",
        ("rust", "trait_item") => "trait",
        ("rust", "mod_item") => "module",
        ("java", "class_declaration") => "class",
        ("java", "interface_declaration") => "interface",
        ("java", "enum_declaration") => "enum",
        ("java", "record_declaration") => "class",
        ("java", "method_declaration") => "method",
        ("java", "constructor_declaration") => "method",
        ("kotlin", "class_declaration") => "class",
        ("kotlin", "object_declaration") => "object",
        ("kotlin", "function_declaration") => "function",
        _ => return None,
    };
    let name = tree_sitter_node_name(node, text)?;
    Some((kind.to_string(), name))
}

fn tree_sitter_node_name(node: Node<'_>, text: &str) -> Option<String> {
    if let Some(name) = node.child_by_field_name("name") {
        return name.utf8_text(text.as_bytes()).ok().map(str::to_string);
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(
            child.kind(),
            "identifier" | "type_identifier" | "simple_identifier"
        ) {
            return child.utf8_text(text.as_bytes()).ok().map(str::to_string);
        }
    }
    None
}

fn extract_symbols_structural(path: &str, text: &str, language: &str) -> Vec<Symbol> {
    let lines: Vec<&str> = text.lines().collect();
    let mut symbols = Vec::new();
    let mut parent_stack: Vec<(String, usize)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        while parent_stack.last().is_some_and(|(_, end)| *end < line_no) {
            parent_stack.pop();
        }
        let prev_line = if idx > 0 { Some(lines[idx - 1]) } else { None };
        if let Some((kind, name)) = parse_symbol_line(line, language, prev_line) {
            let end = block_end(&lines, idx, language);
            let snippet = lines[idx..end].join("\n");
            let parent_name = parent_stack.last().map(|(n, _)| n.clone());
            let qualified = parent_name
                .as_ref()
                .map(|p| format!("{p}.{name}"))
                .or_else(|| Some(name.clone()));
            let kind = if is_test_symbol(&name, line, language) {
                "test".to_string()
            } else {
                kind
            };
            if matches!(
                kind.as_str(),
                "class"
                    | "struct"
                    | "interface"
                    | "trait"
                    | "enum"
                    | "object"
                    | "activity"
                    | "service"
                    | "receiver"
                    | "provider"
            ) {
                parent_stack.push((name.clone(), end));
            }
            symbols.push(Symbol {
                id: None,
                file_id: None,
                path: path.to_string(),
                name,
                qualified_name: qualified,
                kind,
                language: language.to_string(),
                parent_name,
                start_line: line_no,
                end_line: end,
                signature_start_line: line_no,
                signature_end_line: line_no,
                content_hash: hash_text(&snippet),
                confidence: "structural_parser".to_string(),
            });
        }
    }
    symbols
}

fn parse_symbol_line(
    line: &str,
    language: &str,
    prev_line: Option<&str>,
) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
        return None;
    }
    match language {
        "rust" => parse_after_keywords(
            trimmed,
            &[
                ("fn ", "function"),
                ("struct ", "struct"),
                ("enum ", "enum"),
                ("trait ", "trait"),
                ("mod ", "module"),
            ],
        ),
        "python" => {
            if let Some(name) = after_prefix_name(trimmed, "def ") {
                Some(("function".to_string(), name))
            } else if let Some(name) = after_prefix_name(trimmed, "async def ") {
                Some(("function".to_string(), name))
            } else {
                after_prefix_name(trimmed, "class ").map(|n| ("class".to_string(), n))
            }
        }
        "typescript" | "javascript" => parse_after_keywords(
            trimmed,
            &[
                ("function ", "function"),
                ("class ", "class"),
                ("interface ", "interface"),
                ("type ", "type_alias"),
            ],
        )
        .or_else(|| after_keyword_name(trimmed, "const ").map(|n| ("constant".to_string(), n)))
        .or_else(|| method_name(trimmed).map(|n| ("method".to_string(), n))),
        "go" => {
            if trimmed.starts_with("func (") {
                method_name_after_receiver(trimmed).map(|n| ("method".to_string(), n))
            } else if let Some(name) = after_prefix_name(trimmed, "func ") {
                Some(("function".to_string(), name))
            } else if trimmed.starts_with("type ") && trimmed.contains(" struct") {
                after_prefix_name(trimmed, "type ").map(|n| ("struct".to_string(), n))
            } else if trimmed.starts_with("type ") && trimmed.contains(" interface") {
                after_prefix_name(trimmed, "type ").map(|n| ("interface".to_string(), n))
            } else {
                None
            }
        }
        "java" => parse_after_keywords(
            trimmed,
            &[
                ("class ", "class"),
                ("interface ", "interface"),
                ("enum ", "enum"),
                ("record ", "class"),
            ],
        )
        .or_else(|| java_method_name(trimmed).map(|n| ("method".to_string(), n))),
        "kotlin" => parse_after_keywords(
            trimmed,
            &[
                ("class ", "class"),
                ("interface ", "interface"),
                ("enum class ", "enum"),
                ("object ", "object"),
            ],
        )
        .or_else(|| after_keyword_name(trimmed, "fun ").map(|n| ("function".to_string(), n))),
        "android_xml" => parse_android_component(trimmed),
        _ => {
            let _ = prev_line;
            None
        }
    }
}

fn parse_after_keywords(line: &str, keywords: &[(&str, &str)]) -> Option<(String, String)> {
    for (keyword, kind) in keywords {
        if let Some(name) = after_keyword_name(line, keyword) {
            return Some((kind.to_string(), name));
        }
    }
    None
}

fn after_keyword_name(line: &str, keyword: &str) -> Option<String> {
    let idx = line.find(keyword)?;
    let rest = &line[idx + keyword.len()..];
    identifier_prefix(rest)
}

fn after_prefix_name(line: &str, prefix: &str) -> Option<String> {
    line.strip_prefix(prefix).and_then(identifier_prefix)
}

fn identifier_prefix(s: &str) -> Option<String> {
    let mut out = String::new();
    for c in s.trim_start().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
            out.push(c);
        } else {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn method_name(line: &str) -> Option<String> {
    if !line.contains('(')
        || line.starts_with("if ")
        || line.starts_with("for ")
        || line.starts_with("while ")
    {
        return None;
    }
    let before = line.split('(').next()?.trim();
    let name = before.split_whitespace().last()?;
    identifier_prefix(name)
}

fn method_name_after_receiver(line: &str) -> Option<String> {
    let after_receiver = line.split(')').nth(1)?.trim();
    identifier_prefix(after_receiver)
}

fn java_method_name(line: &str) -> Option<String> {
    if line.contains(" class ")
        || line.contains(" interface ")
        || !line.contains('(')
        || !line.contains(')')
        || line.ends_with(';')
    {
        return None;
    }
    let name = line.split('(').next()?.split_whitespace().last()?;
    identifier_prefix(name)
}

fn parse_android_component(line: &str) -> Option<(String, String)> {
    let kind = ["activity", "service", "receiver", "provider"]
        .iter()
        .find(|k| line.starts_with(&format!("<{k} ")) || line.starts_with(&format!("<{k}>")))?;
    let name = attr_value(line, "android:name").unwrap_or_else(|| kind.to_string());
    Some((kind.to_string(), name))
}

fn attr_value(line: &str, key: &str) -> Option<String> {
    let idx = line.find(key)?;
    let after = &line[idx + key.len()..];
    let quote = after.find('"')?;
    let rest = &after[quote + 1..];
    Some(rest.split('"').next()?.to_string())
}

fn is_test_symbol(name: &str, line: &str, language: &str) -> bool {
    name.to_ascii_lowercase().starts_with("test")
        || matches!(language, "java" | "kotlin") && line.contains("@Test")
        || matches!(language, "typescript" | "javascript")
            && (line.contains("test(") || line.contains("it("))
}

fn block_end(lines: &[&str], start: usize, language: &str) -> usize {
    if language == "python" {
        let base_indent = count_indent(lines[start]);
        let mut end = start + 1;
        for (idx, line) in lines.iter().enumerate().skip(start + 1) {
            if line.trim().is_empty() {
                end = idx + 1;
                continue;
            }
            if count_indent(line) <= base_indent {
                break;
            }
            end = idx + 1;
        }
        return end;
    }
    if language == "android_xml" {
        return start + 1;
    }
    let mut balance = 0i64;
    let mut seen_open = false;
    for (idx, line) in lines.iter().enumerate().skip(start) {
        let stripped = strip_strings(line);
        for ch in stripped.chars() {
            if ch == '{' {
                seen_open = true;
                balance += 1;
            } else if ch == '}' {
                balance -= 1;
            }
        }
        if seen_open && balance <= 0 {
            return idx + 1;
        }
        if !seen_open && idx > start && line.trim_end().ends_with(';') {
            return idx + 1;
        }
    }
    (start + 25).min(lines.len())
}

fn count_indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

fn strip_strings(line: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    let mut quote = '\0';
    let mut escaped = false;
    for c in line.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                in_string = false;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            in_string = true;
            quote = c;
        } else {
            out.push(c);
        }
    }
    out
}

fn declared_package(text: &str, language: Option<&str>) -> Option<String> {
    for line in text.lines().take(80) {
        let trimmed = line.trim();
        match language {
            Some("java") | Some("kotlin") => {
                if let Some(rest) = trimmed.strip_prefix("package ") {
                    return Some(rest.trim_end_matches(';').trim().to_string());
                }
            }
            Some("go") => {
                if let Some(rest) = trimmed.strip_prefix("package ") {
                    return Some(rest.trim().to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_imports(text: &str, language: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        match language {
            Some("rust") => {
                if let Some(rest) = trimmed.strip_prefix("use ") {
                    out.push(rest.trim_end_matches(';').to_string());
                } else if let Some(rest) = trimmed.strip_prefix("mod ") {
                    out.push(rest.trim_end_matches(';').to_string());
                }
            }
            Some("typescript") | Some("javascript") => {
                if let Some(module) = quoted_after(trimmed, "from ") {
                    out.push(module);
                } else if let Some(module) = quoted_after(trimmed, "import ") {
                    out.push(module);
                } else if let Some(module) = quoted_after(trimmed, "require(") {
                    out.push(module);
                }
            }
            Some("python") => {
                if let Some(rest) = trimmed.strip_prefix("from ") {
                    out.push(rest.split_whitespace().next().unwrap_or("").to_string());
                } else if let Some(rest) = trimmed.strip_prefix("import ") {
                    out.extend(rest.split(',').map(|s| s.trim().to_string()));
                }
            }
            Some("go") | Some("java") | Some("kotlin") => {
                if let Some(rest) = trimmed.strip_prefix("import ") {
                    out.push(rest.trim_matches('"').trim_end_matches(';').to_string());
                }
            }
            _ => {}
        }
    }
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

fn quoted_after(line: &str, marker: &str) -> Option<String> {
    let idx = line.find(marker)?;
    let after = &line[idx + marker.len()..];
    let q = after.find(['"', '\''])?;
    let quote = after.as_bytes()[q] as char;
    let rest = &after[q + 1..];
    Some(rest.split(quote).next()?.to_string())
}

fn resolve_import_graph(
    conn: &Connection,
    repo_id: i64,
    root: &Path,
    _package_by_file: &HashMap<String, Option<String>>,
) -> Result<()> {
    let files = load_files(conn, repo_id)?;
    let mut package_to_file = HashMap::new();
    for file in &files {
        if let Some(pkg) = &file.package_name {
            package_to_file.insert(
                format!("{}.{}", pkg, file_stem(&file.path)),
                file.id.unwrap_or_default(),
            );
        }
    }
    let unresolved: Vec<(i64, i64, String)> = conn
        .prepare("SELECT id, source_id, label FROM graph_edges WHERE repository_id = ?1 AND target_kind = 'unresolved_import'")?
        .query_map(params![repo_id], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?)))?
        .filter_map(Result::ok)
        .collect();
    for (edge_id, source_id, label) in unresolved {
        let source_path: Option<String> = conn
            .query_row(
                "SELECT path FROM files WHERE id = ?1",
                params![source_id],
                |row| row.get(0),
            )
            .optional()?;
        let target = resolve_import_label(
            root,
            source_path.as_deref(),
            &label,
            &files,
            &package_to_file,
        );
        if let Some(target_id) = target {
            conn.execute(
                "UPDATE graph_edges SET target_kind = 'file', target_id = ?1, confidence = 'resolved_import' WHERE id = ?2",
                params![target_id, edge_id],
            )?;
        }
    }
    Ok(())
}

fn resolve_import_label(
    root: &Path,
    source_path: Option<&str>,
    label: &str,
    files: &[FileInfo],
    package_to_file: &HashMap<String, i64>,
) -> Option<i64> {
    if let Some(id) = package_to_file.get(label) {
        return Some(*id);
    }
    if label.starts_with('.') {
        if let Some(source) = source_path {
            let base = root.join(source).parent()?.to_path_buf();
            let candidate = base.join(label);
            for ext in ["ts", "tsx", "js", "jsx", "py", "rs", "go", "java", "kt"] {
                let rel = candidate
                    .with_extension(ext)
                    .strip_prefix(root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(file) = files.iter().find(|f| f.path == rel) {
                    return file.id;
                }
            }
        }
    }
    let normalized = label.replace("::", "/").replace('.', "/");
    files
        .iter()
        .find(|f| {
            f.path.ends_with(&format!("{normalized}.rs"))
                || f.path.ends_with(&format!("{normalized}.py"))
                || f.path.ends_with(&format!("{normalized}.java"))
                || f.path.ends_with(&format!("{normalized}.kt"))
        })
        .and_then(|f| f.id)
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

fn load_files(conn: &Connection, repo_id: i64) -> Result<Vec<FileInfo>> {
    let mut stmt = conn.prepare(
        "SELECT id, path, language, size_bytes, line_count, content_hash, is_test, is_generated, package_name FROM files WHERE repository_id = ?1",
    )?;
    let rows = stmt.query_map(params![repo_id], |row| {
        Ok(FileInfo {
            id: row.get(0)?,
            path: row.get(1)?,
            language: row.get(2)?,
            size_bytes: row.get::<_, i64>(3)? as u64,
            line_count: row.get::<_, i64>(4)? as usize,
            content_hash: row.get(5)?,
            is_test: row.get::<_, i64>(6)? != 0,
            is_generated: row.get::<_, i64>(7)? != 0,
            package_name: row.get(8)?,
        })
    })?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn stats(root: &Path) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let files: i64 = conn.query_row(
        "SELECT COUNT(*) FROM files WHERE repository_id = ?1",
        params![repo_id],
        |r| r.get(0),
    )?;
    let symbols: i64 = conn.query_row(
        "SELECT COUNT(*) FROM symbols WHERE repository_id = ?1",
        params![repo_id],
        |r| r.get(0),
    )?;
    let edges: i64 = conn.query_row(
        "SELECT COUNT(*) FROM graph_edges WHERE repository_id = ?1",
        params![repo_id],
        |r| r.get(0),
    )?;
    let embeddings: i64 = conn.query_row(
        "SELECT COUNT(*) FROM embeddings WHERE repository_id = ?1",
        params![repo_id],
        |r| r.get(0),
    )?;
    let languages: Vec<Value> = conn
        .prepare("SELECT COALESCE(language, 'unknown'), COUNT(*) FROM files WHERE repository_id = ?1 GROUP BY language ORDER BY COUNT(*) DESC")?
        .query_map(params![repo_id], |row| Ok(json!({"language": row.get::<_, String>(0)?, "count": row.get::<_, i64>(1)?})))?
        .filter_map(Result::ok)
        .collect();
    Ok(
        json!({ "repository": root, "files": files, "symbols": symbols, "graph_edges": edges, "embeddings": embeddings, "languages": languages }),
    )
}

fn repo_map(root: &Path, budget: usize) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let mut items = Vec::new();
    let mut used = 0usize;
    let mut stmt = conn.prepare(
        "SELECT f.path, COALESCE(f.language, 'unknown'), f.is_test, f.line_count, COUNT(s.id)
         FROM files f LEFT JOIN symbols s ON s.file_id = f.id
         WHERE f.repository_id = ?1
         GROUP BY f.id ORDER BY f.is_test, COUNT(s.id) DESC, f.path LIMIT 500",
    )?;
    for row in stmt.query_map(params![repo_id], |row| {
        Ok(json!({
            "path": row.get::<_, String>(0)?,
            "language": row.get::<_, String>(1)?,
            "is_test": row.get::<_, i64>(2)? != 0,
            "line_count": row.get::<_, i64>(3)?,
            "symbol_count": row.get::<_, i64>(4)?,
        }))
    })? {
        let item = row?;
        let tokens = estimate_tokens(&item.to_string(), "gpt-4o");
        if used + tokens > budget {
            break;
        }
        used += tokens;
        items.push(item);
    }
    Ok(json!({ "repository": root, "estimated_tokens": used, "files": items }))
}

fn find_symbols(root: &Path, args: FindSymbolArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let needle = args.name.to_ascii_lowercase();
    let mut symbols = query_symbols(&conn, repo_id)?;
    symbols.retain(|s| {
        (s.name.to_ascii_lowercase().contains(&needle)
            || s.qualified_name
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .contains(&needle))
            && args.kind.as_ref().map_or(true, |k| s.kind == *k)
            && args.path.as_ref().map_or(true, |p| s.path.contains(p))
    });
    symbols.sort_by(|a, b| {
        let ae = (a.name == args.name) as i32;
        let be = (b.name == args.name) as i32;
        be.cmp(&ae)
            .then(a.path.cmp(&b.path))
            .then(a.start_line.cmp(&b.start_line))
    });
    symbols.truncate(args.limit);
    Ok(json!({ "symbols": symbols }))
}

fn query_symbols(conn: &Connection, repo_id: i64) -> Result<Vec<Symbol>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.file_id, f.path, s.name, s.qualified_name, s.kind, s.language, s.parent_name,
                s.start_line, s.end_line, s.signature_start_line, s.signature_end_line, s.content_hash, s.confidence
         FROM symbols s JOIN files f ON f.id = s.file_id WHERE s.repository_id = ?1",
    )?;
    let rows = stmt.query_map(params![repo_id], |row| {
        Ok(Symbol {
            id: row.get(0)?,
            file_id: row.get(1)?,
            path: row.get(2)?,
            name: row.get(3)?,
            qualified_name: row.get(4)?,
            kind: row.get(5)?,
            language: row.get(6)?,
            parent_name: row.get(7)?,
            start_line: row.get::<_, i64>(8)? as usize,
            end_line: row.get::<_, i64>(9)? as usize,
            signature_start_line: row.get::<_, i64>(10)? as usize,
            signature_end_line: row.get::<_, i64>(11)? as usize,
            content_hash: row.get(12)?,
            confidence: row.get(13)?,
        })
    })?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn refs(root: &Path, args: RefsArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let symbol = query_symbols(&conn, repo_id)?
        .into_iter()
        .find(|s| s.id == Some(args.symbol_id))
        .ok_or_else(|| anyhow!("symbol not found: {}", args.symbol_id))?;
    let mut matches = Vec::new();
    for file in load_files(&conn, repo_id)? {
        let text = fs::read_to_string(root.join(&file.path)).unwrap_or_default();
        for (idx, line) in text.lines().enumerate() {
            if contains_identifier(line, &symbol.name) {
                matches.push(json!({
                    "path": file.path,
                    "start_line": idx + 1,
                    "end_line": idx + 1,
                    "confidence": if file.path == symbol.path && idx + 1 == symbol.start_line { "definition" } else { "structural_identifier" },
                    "content": line.trim()
                }));
                if matches.len() >= args.limit {
                    break;
                }
            }
        }
        if matches.len() >= args.limit {
            break;
        }
    }
    if let Some(server) = args.lsp_server {
        matches.push(json!({ "confidence": "lsp_available", "note": "Use ace lsp references for exact LSP semantic references.", "server": server }));
    }
    Ok(json!({ "symbol": symbol, "references": matches }))
}

fn contains_identifier(line: &str, ident: &str) -> bool {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .any(|part| part == ident)
}

fn build_context(root: &Path, args: ContextArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let terms = task_terms(&args.task);
    let symbols = query_symbols(&conn, repo_id)?;
    let files = load_files(&conn, repo_id)?;
    let graph = graph_distances(&conn, repo_id)?;
    let mut candidates = Vec::new();

    for symbol in symbols {
        if args
            .focus_path
            .as_ref()
            .map_or(false, |p| !symbol.path.contains(p))
        {
            continue;
        }
        let text = fs::read_to_string(root.join(&symbol.path)).unwrap_or_default();
        let content = slice_lines(&text, symbol.start_line, symbol.end_line);
        let score = rank_candidate(&symbol, &content, &terms, &graph);
        if score > 0.01 {
            candidates.push((score, symbol, content, "symbol_match".to_string()));
        }
    }

    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    let mut used = 0usize;
    let mut seen = HashSet::new();
    let mut primary = Vec::new();
    let mut tests = Vec::new();
    for (score, symbol, content, reason) in candidates {
        let key = format!("{}:{}:{}", symbol.path, symbol.start_line, symbol.end_line);
        if !seen.insert(key) {
            continue;
        }
        let tokens = estimate_tokens(&content, "gpt-4o");
        if used + tokens > args.budget {
            continue;
        }
        used += tokens;
        let item = EvidenceItem {
            path: symbol.path.clone(),
            start_line: symbol.start_line,
            end_line: symbol.end_line,
            kind: symbol.kind.clone(),
            symbol: symbol.name.clone(),
            confidence: symbol.confidence.clone(),
            reason,
            score,
            estimated_tokens: tokens,
            content_hash: symbol.content_hash.clone(),
            content,
        };
        if is_test_file(&item.path, Some(&symbol.language)) || symbol.kind == "test" {
            tests.push(item);
        } else {
            primary.push(item);
        }
    }

    if tests.is_empty() {
        for file in files.iter().filter(|f| f.is_test) {
            if terms.iter().any(|t| {
                file.path
                    .to_ascii_lowercase()
                    .contains(&t.to_ascii_lowercase())
            }) {
                let text = fs::read_to_string(root.join(&file.path)).unwrap_or_default();
                let content = first_lines(&text, 160);
                let tokens = estimate_tokens(&content, "gpt-4o");
                if used + tokens <= args.budget {
                    used += tokens;
                    tests.push(EvidenceItem {
                        path: file.path.clone(),
                        start_line: 1,
                        end_line: content.lines().count(),
                        kind: "test_file_slice".to_string(),
                        symbol: file_stem(&file.path),
                        confidence: "path_match".to_string(),
                        reason: "test path matched task terms".to_string(),
                        score: 1.0,
                        estimated_tokens: tokens,
                        content_hash: file.content_hash.clone(),
                        content,
                    });
                }
            }
        }
    }

    let mut edit_scope: Vec<String> = primary
        .iter()
        .chain(tests.iter())
        .map(|i| i.path.clone())
        .collect();
    edit_scope.sort();
    edit_scope.dedup();
    let avoid: Vec<Value> = files
        .iter()
        .filter(|f| !edit_scope.contains(&f.path) && terms.iter().any(|t| f.path.to_ascii_lowercase().contains(&t.to_ascii_lowercase())))
        .take(10)
        .map(|f| json!({"path": f.path, "reason": "weak path-only match; no selected symbol evidence"}))
        .collect();

    Ok(json!({
        "task": args.task,
        "task_id": stable_task_id(&args.task),
        "budget": { "requested_tokens": args.budget, "estimated_tokens": used, "trimmed": used >= args.budget },
        "interpretation": {
            "intent": infer_intent(&args.task),
            "keywords": terms,
            "candidate_symbols": primary.iter().take(8).map(|i| i.symbol.clone()).collect::<Vec<_>>()
        },
        "primary_evidence": primary,
        "related_tests": tests,
        "graph_hints": graph_hints(&conn, repo_id, &edit_scope)?,
        "session_facts": valid_facts(&conn, repo_id, &stable_task_id(&args.task))?,
        "suggested_edit_scope": edit_scope,
        "avoid_unless_needed": avoid,
        "open_questions": if primary.is_empty() { vec!["No strong implementation evidence found. Try a narrower task or focus path."] } else { Vec::<&str>::new() }
    }))
}

fn task_terms(task: &str) -> Vec<String> {
    let mut out = Vec::new();
    let stop = [
        "the", "and", "for", "with", "that", "this", "fix", "add", "update", "where", "should",
        "return",
    ];
    for raw in task.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
        if raw.len() > 2
            && !stop.contains(&raw.to_ascii_lowercase().as_str())
            && !out.contains(&raw.to_string())
        {
            out.push(raw.to_string());
        }
    }
    out
}

fn rank_candidate(
    symbol: &Symbol,
    content: &str,
    terms: &[String],
    graph: &HashMap<String, usize>,
) -> f64 {
    let lower_name = symbol.name.to_ascii_lowercase();
    let lower_path = symbol.path.to_ascii_lowercase();
    let lower_content = content.to_ascii_lowercase();
    let task_relevance = terms
        .iter()
        .map(|t| {
            let lt = t.to_ascii_lowercase();
            if lower_name == lt {
                3.0
            } else if lower_name.contains(&lt) {
                2.0
            } else if lower_path.contains(&lt) {
                1.0
            } else if lower_content.contains(&lt) {
                0.5
            } else {
                0.0
            }
        })
        .sum::<f64>();
    let symbol_proximity = if matches!(
        symbol.kind.as_str(),
        "function" | "method" | "class" | "struct" | "interface" | "activity"
    ) {
        1.0
    } else {
        0.5
    };
    let graph_distance_score = graph
        .get(&symbol.path)
        .map_or(0.0, |d| 1.0 / (*d as f64 + 1.0));
    let test_coupling_score =
        if symbol.kind == "test" || is_test_file(&symbol.path, Some(&symbol.language)) {
            0.8
        } else {
            0.2
        };
    let recent_change_score = 0.1;
    let token_cost_penalty = estimate_tokens(content, "gpt-4o") as f64 / 10_000.0;
    let low_confidence_penalty = if symbol.confidence.contains("structural") {
        0.0
    } else {
        0.4
    };
    task_relevance * 0.30
        + symbol_proximity * 0.25
        + graph_distance_score * 0.20
        + test_coupling_score * 0.15
        + recent_change_score * 0.10
        - token_cost_penalty
        - low_confidence_penalty
}

fn graph_distances(conn: &Connection, repo_id: i64) -> Result<HashMap<String, usize>> {
    let mut out = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT DISTINCT f.path FROM graph_edges e JOIN files f ON f.id = e.target_id WHERE e.repository_id = ?1 AND e.target_kind = 'file'",
    )?;
    for path in stmt.query_map(params![repo_id], |row| row.get::<_, String>(0))? {
        out.insert(path?, 1);
    }
    Ok(out)
}

fn graph_hints(conn: &Connection, repo_id: i64, scope: &[String]) -> Result<Vec<Value>> {
    if scope.is_empty() {
        return Ok(vec![]);
    }
    let files: HashMap<i64, String> = load_files(conn, repo_id)?
        .into_iter()
        .filter_map(|f| Some((f.id?, f.path)))
        .collect();
    let scope_set: HashSet<String> = scope.iter().cloned().collect();
    let mut hints = Vec::new();
    let mut stmt = conn.prepare("SELECT source_id, target_id, edge_kind, confidence, label FROM graph_edges WHERE repository_id = ?1 AND target_kind = 'file' LIMIT 100")?;
    for row in stmt.query_map(params![repo_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })? {
        let (source_id, target_id, kind, confidence, label) = row?;
        let Some(source) = files.get(&source_id) else {
            continue;
        };
        let Some(target) = files.get(&target_id) else {
            continue;
        };
        if scope_set.contains(source) || scope_set.contains(target) {
            hints.push(json!({ "kind": kind, "from": source, "to": target, "confidence": confidence, "label": label }));
        }
    }
    Ok(hints)
}

fn infer_intent(task: &str) -> &'static str {
    let lower = task.to_ascii_lowercase();
    if ["fix", "bug", "fail", "error"]
        .iter()
        .any(|w| lower.contains(w))
    {
        "bugfix"
    } else if ["add", "create", "implement"]
        .iter()
        .any(|w| lower.contains(w))
    {
        "feature"
    } else if lower.contains("refactor") {
        "refactor"
    } else {
        "investigation"
    }
}

fn stable_task_id(task: &str) -> String {
    let hash = hash_text(task);
    format!("task-{}", &hash["sha256:".len().."sha256:".len() + 12])
}

fn slice_lines(text: &str, start: usize, end: usize) -> String {
    text.lines()
        .skip(start.saturating_sub(1))
        .take(end.saturating_sub(start) + 1)
        .collect::<Vec<_>>()
        .join("\n")
}

fn first_lines(text: &str, count: usize) -> String {
    text.lines().take(count).collect::<Vec<_>>().join("\n")
}

fn estimate_tokens(text: &str, model: &str) -> usize {
    let mut tokens = 0usize;
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            current.push(ch);
        } else {
            tokens += token_count_for_word(&current);
            current.clear();
            if !ch.is_whitespace() {
                tokens += if ch as u32 > 0x2E80 { 1 } else { 1 };
            }
        }
    }
    tokens += token_count_for_word(&current);
    match model {
        "gpt-4o" | "o4-mini" | "gpt-5" => tokens,
        _ => tokens,
    }
}

fn token_count_for_word(word: &str) -> usize {
    if word.is_empty() {
        return 0;
    }
    let snake = word.split('_').filter(|p| !p.is_empty()).count().max(1);
    let camel = word
        .chars()
        .filter(|c| c.is_ascii_uppercase())
        .count()
        .max(1);
    snake.max(camel)
}

fn structural_search(root: &Path, args: StructuralArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let pattern = StructuralPattern::parse(&args.pattern);
    let mut matches = Vec::new();
    for file in load_files(&conn, repo_id)? {
        if args
            .language
            .as_ref()
            .map_or(false, |l| file.language.as_deref() != Some(l))
        {
            continue;
        }
        if args.path.as_ref().map_or(false, |p| !file.path.contains(p)) {
            continue;
        }
        let text = fs::read_to_string(root.join(&file.path)).unwrap_or_default();
        for (idx, line) in text.lines().enumerate() {
            if pattern.matches(line) {
                matches.push(json!({
                    "path": file.path,
                    "start_line": idx + 1,
                    "end_line": idx + 1,
                    "language": file.language,
                    "confidence": "structural_pattern",
                    "content": line.trim()
                }));
                if matches.len() >= args.limit {
                    return Ok(json!({ "matches": matches }));
                }
            }
        }
    }
    Ok(json!({ "matches": matches }))
}

struct StructuralPattern {
    pieces: Vec<String>,
}

impl StructuralPattern {
    fn parse(pattern: &str) -> Self {
        let pieces = pattern
            .split_whitespace()
            .filter(|p| !p.starts_with('$'))
            .map(|p| {
                p.trim_matches(|c: char| {
                    !c.is_ascii_alphanumeric() && c != '_' && c != '<' && c != '>'
                })
                .to_string()
            })
            .filter(|p| !p.is_empty())
            .collect();
        Self { pieces }
    }

    fn matches(&self, line: &str) -> bool {
        let lower = line.to_ascii_lowercase();
        self.pieces
            .iter()
            .all(|p| lower.contains(&p.to_ascii_lowercase()))
    }
}

fn upsert_embedding(
    conn: &Connection,
    repo_id: i64,
    kind: &str,
    id: i64,
    text: &str,
) -> Result<()> {
    let vector = embed(text);
    conn.execute(
        "INSERT INTO embeddings(repository_id, entity_kind, entity_id, text_hash, vector_json, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(repository_id, entity_kind, entity_id) DO UPDATE SET
           text_hash=excluded.text_hash, vector_json=excluded.vector_json, updated_at=excluded.updated_at",
        params![repo_id, kind, id, hash_text(text), serde_json::to_string(&vector)?, now_string()],
    )?;
    Ok(())
}

fn embed(text: &str) -> Vec<f64> {
    let mut vec = vec![0.0f64; EMBED_DIMS];
    for term in task_terms(text) {
        let mut h = Sha256::new();
        h.update(term.to_ascii_lowercase().as_bytes());
        let bytes = h.finalize();
        let idx = bytes[0] as usize % EMBED_DIMS;
        let sign = if bytes[1] % 2 == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign;
    }
    let norm = vec.iter().map(|v| v * v).sum::<f64>().sqrt();
    if norm > 0.0 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

fn embed_search(root: &Path, args: EmbedSearchArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let q = embed(&args.query);
    let mut rows = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT entity_kind, entity_id, vector_json FROM embeddings WHERE repository_id = ?1",
    )?;
    for row in stmt.query_map(params![repo_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })? {
        let (kind, id, raw) = row?;
        let v: Vec<f64> = serde_json::from_str(&raw)?;
        let score = cosine(&q, &v);
        rows.push((score, kind, id));
    }
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
    let mut results = Vec::new();
    for (score, kind, id) in rows.into_iter().take(args.limit) {
        let target = if kind == "file" {
            conn.query_row("SELECT path FROM files WHERE id = ?1", params![id], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .map(|path| json!({"path": path}))
        } else {
            conn.query_row(
                "SELECT s.name, s.kind, f.path, s.start_line FROM symbols s JOIN files f ON f.id = s.file_id WHERE s.id = ?1",
                params![id],
                |r| Ok(json!({"name": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?, "path": r.get::<_, String>(2)?, "start_line": r.get::<_, i64>(3)?})),
            )
            .optional()?
        };
        if let Some(target) = target {
            results.push(json!({ "score": score, "entity_kind": kind, "entity_id": id, "target": target, "confidence": "local_hash_embedding" }));
        }
    }
    Ok(json!({ "query": args.query, "results": results }))
}

fn cosine(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn test_summary(root: &Path, args: TestSummaryArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let logs_dir = state_dir(root).join("logs");
    fs::create_dir_all(&logs_dir)?;
    let raw_path = logs_dir.join(format!("command-{}.log", now_string()));
    let mut cmd = Command::new(&args.command[0]);
    if args.command.len() > 1 {
        cmd.args(&args.command[1..]);
    }
    let output = cmd
        .current_dir(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    let mut combined = String::from_utf8_lossy(&output.stdout).to_string();
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    fs::write(&raw_path, &combined)?;
    let summary = compress_log(&args.command, output.status.code().unwrap_or(1), &combined);
    conn.execute(
        "INSERT INTO command_runs(repository_id, command, exit_code, status, raw_log_path, summary_json, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            repo_id,
            args.command.join(" "),
            summary["exit_code"].as_i64(),
            summary["status"].as_str(),
            raw_path.to_string_lossy(),
            summary.to_string(),
            now_string()
        ],
    )?;
    let mut with_path = summary;
    with_path["raw_log_path"] = json!(raw_path);
    Ok(with_path)
}

fn compress_log(command: &[String], exit_code: i32, output: &str) -> Value {
    let mut failures = Vec::new();
    let mut locations = Vec::new();
    let mut summary_lines = Vec::new();
    for (idx, line) in output.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("failed")
            || lower.contains("failure")
            || lower.contains("error")
            || lower.contains("panic")
            || lower.contains("assert")
        {
            summary_lines.push(line.trim().to_string());
        }
        if exit_code != 0 && (lower.contains("failed") || lower.contains("failure")) {
            failures.push(json!({ "name": line.trim(), "line": idx + 1 }));
        }
        if let Some((path, line_no)) = parse_location(line) {
            locations.push(json!({ "path": path, "line": line_no, "content": line.trim() }));
        }
    }
    summary_lines.truncate(80);
    failures.truncate(20);
    locations.truncate(50);
    json!({
        "command": command.join(" "),
        "status": if exit_code == 0 { "passed" } else { "failed" },
        "exit_code": exit_code,
        "failures": failures,
        "locations": locations,
        "summary_lines": summary_lines,
        "estimated_tokens": estimate_tokens(&summary_lines.join("\n"), "gpt-4o")
    })
}

fn parse_location(line: &str) -> Option<(String, usize)> {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b':' {
            let before = line[..i].trim();
            let after = &line[i + 1..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() && before.contains('.') && !before.contains(' ') {
                return Some((before.to_string(), digits.parse().ok()?));
            }
        }
    }
    None
}

fn record_fact(root: &Path, args: RecordFactArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    let evidence = evidence_from_args(root, &args.evidence)?;
    conn.execute(
        "INSERT INTO session_facts(repository_id, task_id, fact_type, fact, confidence, evidence_json, invalidation_json, status, created_at, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, 'valid', ?8, ?8)",
        params![
            repo_id,
            args.task_id,
            args.fact_type,
            args.fact,
            args.confidence,
            serde_json::to_string(&evidence)?,
            json!({"rules": ["file_hash_change", "branch_change"]}).to_string(),
            now_string()
        ],
    )?;
    Ok(json!({ "recorded": true, "evidence": evidence }))
}

fn evidence_from_args(root: &Path, evidence: &[String]) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for item in evidence {
        let path = item.split(':').next().unwrap_or(item);
        let full = root.join(path);
        let hash = fs::read_to_string(&full)
            .map(|s| hash_text(&s))
            .unwrap_or_default();
        out.push(json!({ "path": path, "content_hash": hash }));
    }
    Ok(out)
}

fn valid_facts(conn: &Connection, repo_id: i64, task_id: &str) -> Result<Vec<Value>> {
    let mut facts = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT fact, fact_type, confidence, evidence_json, status FROM session_facts
         WHERE repository_id = ?1 AND status = 'valid' AND (task_id = ?2 OR task_id = '*')
         ORDER BY updated_at DESC LIMIT 20",
    )?;
    for row in stmt.query_map(params![repo_id, task_id], |row| {
        Ok(json!({
            "fact": row.get::<_, String>(0)?,
            "fact_type": row.get::<_, String>(1)?,
            "confidence": row.get::<_, f64>(2)?,
            "evidence": serde_json::from_str::<Value>(&row.get::<_, String>(3)?).unwrap_or(Value::Null),
            "status": row.get::<_, String>(4)?
        }))
    })? {
        facts.push(row?);
    }
    Ok(facts)
}

fn invalidate_stale_facts(conn: &Connection, repo_id: i64, root: &Path) -> Result<()> {
    let facts: Vec<(i64, String)> = conn
        .prepare("SELECT id, evidence_json FROM session_facts WHERE repository_id = ?1 AND status = 'valid'")?
        .query_map(params![repo_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .filter_map(Result::ok)
        .collect();
    for (id, raw) in facts {
        let evidence: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        let Some(items) = evidence.as_array() else {
            continue;
        };
        let mut stale = false;
        for item in items {
            let Some(path) = item.get("path").and_then(Value::as_str) else {
                continue;
            };
            let expected = item
                .get("content_hash")
                .and_then(Value::as_str)
                .unwrap_or("");
            let actual = fs::read_to_string(root.join(path))
                .map(|s| hash_text(&s))
                .unwrap_or_default();
            if !expected.is_empty() && expected != actual {
                stale = true;
            }
        }
        if stale {
            conn.execute(
                "UPDATE session_facts SET status = 'stale', updated_at = ?1 WHERE id = ?2",
                params![now_string(), id],
            )?;
        }
    }
    Ok(())
}

fn memory(root: &Path, args: MemoryArgs) -> Result<Value> {
    let conn = connect(root)?;
    let repo_id = repository_id(&conn, root)?;
    match args.command {
        MemoryCommand::List { task_id } => {
            let mut sql = "SELECT id, task_id, fact_type, fact, confidence, status, evidence_json FROM session_facts WHERE repository_id = ?1".to_string();
            if task_id.is_some() {
                sql.push_str(" AND task_id = ?2");
            }
            sql.push_str(" ORDER BY updated_at DESC");
            let mut stmt = conn.prepare(&sql)?;
            let rows: Vec<Value> = if let Some(task_id) = task_id {
                stmt.query_map(params![repo_id, task_id], fact_row)?
                    .filter_map(Result::ok)
                    .collect()
            } else {
                stmt.query_map(params![repo_id], fact_row)?
                    .filter_map(Result::ok)
                    .collect()
            };
            Ok(json!({ "facts": rows }))
        }
        MemoryCommand::Invalidate => {
            invalidate_stale_facts(&conn, repo_id, root)?;
            Ok(json!({ "invalidated": true }))
        }
    }
}

fn fact_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "task_id": row.get::<_, String>(1)?,
        "fact_type": row.get::<_, String>(2)?,
        "fact": row.get::<_, String>(3)?,
        "confidence": row.get::<_, f64>(4)?,
        "status": row.get::<_, String>(5)?,
        "evidence": serde_json::from_str::<Value>(&row.get::<_, String>(6)?).unwrap_or(Value::Null)
    }))
}

fn lsp_command(root: &Path, args: LspArgs) -> Result<Value> {
    match args.command {
        LspCommand::WorkspaceSymbol { server, query } => {
            lsp_request(root, &server, "workspace/symbol", json!({"query": query}))
        }
        LspCommand::Definition {
            server,
            file,
            line,
            character,
        } => lsp_request(
            root,
            &server,
            "textDocument/definition",
            json!({
                "textDocument": {"uri": file_uri(root, &file)},
                "position": {"line": line, "character": character}
            }),
        ),
        LspCommand::References {
            server,
            file,
            line,
            character,
        } => lsp_request(
            root,
            &server,
            "textDocument/references",
            json!({
                "textDocument": {"uri": file_uri(root, &file)},
                "position": {"line": line, "character": character},
                "context": {"includeDeclaration": true}
            }),
        ),
    }
}

fn file_uri(root: &Path, file: &str) -> String {
    format!("file://{}", root.join(file).to_string_lossy())
}

fn lsp_request(root: &Path, server: &str, method: &str, params: Value) -> Result<Value> {
    let mut parts = server.split_whitespace();
    let bin = parts
        .next()
        .ok_or_else(|| anyhow!("empty LSP server command"))?;
    let mut child = Command::new(bin)
        .args(parts)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to start LSP server: {server}"))?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("missing stdin"))?;
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":format!("file://{}", root.display()),"capabilities":{}}});
    write_lsp(&mut stdin, &init)?;
    let request = json!({"jsonrpc":"2.0","id":2,"method":method,"params":params});
    write_lsp(&mut stdin, &request)?;
    drop(stdin);
    let mut output = String::new();
    child.stdout.take().unwrap().read_to_string(&mut output)?;
    let _ = child.kill();
    Ok(json!({ "method": method, "raw": output, "confidence": "exact_lsp_when_server_responds" }))
}

fn write_lsp<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    let body = value.to_string();
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()?;
    Ok(())
}

fn run_mcp(root: &Path) -> Result<()> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    loop {
        let Some(request) = read_mcp_message(&mut reader)? else {
            break;
        };
        let response = handle_mcp(root, request);
        write_mcp_message(&response)?;
    }
    Ok(())
}

fn read_mcp_message<R: BufRead>(reader: &mut R) -> Result<Option<Value>> {
    let mut content_length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(value) = trimmed.strip_prefix("Content-Length:") {
            content_length = Some(value.trim().parse::<usize>()?);
        }
    }
    let Some(len) = content_length else {
        return Ok(None);
    };
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

fn write_mcp_message(value: &Value) -> Result<()> {
    let body = value.to_string();
    print!("Content-Length: {}\r\n\r\n{}", body.len(), body);
    io::stdout().flush()?;
    Ok(())
}

fn handle_mcp(root: &Path, request: Value) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "serverInfo": {"name": "ace", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"tools": {}}
        })),
        "tools/list" => Ok(json!({
            "tools": [
                {"name": "get_repo_map", "description": "Return compact repository map", "inputSchema": {"type":"object","properties":{"token_budget":{"type":"number"}}}},
                {"name": "find_symbol", "description": "Find symbols by name", "inputSchema": {"type":"object","properties":{"name":{"type":"string"},"limit":{"type":"number"}},"required":["name"]}},
                {"name": "find_references", "description": "Find references for symbol id", "inputSchema": {"type":"object","properties":{"symbol_id":{"type":"number"},"limit":{"type":"number"}},"required":["symbol_id"]}},
                {"name": "build_context_bundle", "description": "Build token-bounded context bundle", "inputSchema": {"type":"object","properties":{"task":{"type":"string"},"token_budget":{"type":"number"}},"required":["task"]}},
                {"name": "structural_search", "description": "Search code by structural pattern", "inputSchema": {"type":"object","properties":{"pattern":{"type":"string"},"limit":{"type":"number"}},"required":["pattern"]}},
                {"name": "embed_search", "description": "Search local hash embeddings", "inputSchema": {"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"number"}},"required":["query"]}}
            ]
        })),
        "tools/call" => {
            let params = request.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            handle_tool_call(root, name, args).map(|v| json!({"content":[{"type":"text","text":serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string())}]}))
        }
        _ => Err(anyhow!("unsupported MCP method: {method}")),
    };
    match result {
        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
        Err(err) => {
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":err.to_string()}})
        }
    }
}

fn handle_tool_call(root: &Path, name: &str, args: Value) -> Result<Value> {
    match name {
        "get_repo_map" => repo_map(
            root,
            args.get("token_budget")
                .and_then(Value::as_u64)
                .unwrap_or(2000) as usize,
        ),
        "find_symbol" => find_symbols(
            root,
            FindSymbolArgs {
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                kind: args.get("kind").and_then(Value::as_str).map(str::to_string),
                path: args
                    .get("path_hint")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                limit: args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize,
            },
        ),
        "find_references" => refs(
            root,
            RefsArgs {
                symbol_id: args
                    .get("symbol_id")
                    .and_then(Value::as_i64)
                    .unwrap_or_default(),
                lsp_server: args
                    .get("lsp_server")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                limit: args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize,
            },
        ),
        "build_context_bundle" => build_context(
            root,
            ContextArgs {
                task: args
                    .get("task")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                budget: args
                    .get("token_budget")
                    .and_then(Value::as_u64)
                    .unwrap_or(DEFAULT_BUDGET as u64) as usize,
                focus_path: args
                    .get("focus_path")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                format: "json".to_string(),
            },
        ),
        "structural_search" => structural_search(
            root,
            StructuralArgs {
                pattern: args
                    .get("pattern")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                language: args
                    .get("language")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                path: args
                    .get("path_hint")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                limit: args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize,
            },
        ),
        "embed_search" => embed_search(
            root,
            EmbedSearchArgs {
                query: args
                    .get("query")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                limit: args.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize,
            },
        ),
        _ => Err(anyhow!("unknown tool: {name}")),
    }
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap());
}

fn print_context_markdown(value: &Value) {
    println!("# Context Bundle\n");
    println!("Task: {}\n", value["task"].as_str().unwrap_or(""));
    println!(
        "Estimated tokens: {} / {}\n",
        value["budget"]["estimated_tokens"]
            .as_i64()
            .unwrap_or_default(),
        value["budget"]["requested_tokens"]
            .as_i64()
            .unwrap_or_default()
    );
    println!("## Primary Evidence");
    for item in value["primary_evidence"].as_array().unwrap_or(&vec![]) {
        println!(
            "- {}:{} {} ({}, {})",
            item["path"].as_str().unwrap_or(""),
            item["start_line"].as_i64().unwrap_or_default(),
            item["symbol"].as_str().unwrap_or(""),
            item["kind"].as_str().unwrap_or(""),
            item["confidence"].as_str().unwrap_or("")
        );
    }
    println!("\n## Related Tests");
    for item in value["related_tests"].as_array().unwrap_or(&vec![]) {
        println!(
            "- {}:{}",
            item["path"].as_str().unwrap_or(""),
            item["start_line"].as_i64().unwrap_or_default()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_java_kotlin_android_symbols() {
        let java = "package com.acme;\npublic class MainActivity {\n public void onCreate() {}\n}";
        let kotlin = "package com.acme\nclass LoginViewModel {\n fun submit() {}\n}";
        let xml = r#"<activity android:name=".MainActivity" />"#;
        assert!(extract_symbols("MainActivity.java", java, Some("java"))
            .iter()
            .any(|s| s.name == "MainActivity"));
        assert!(extract_symbols("LoginViewModel.kt", kotlin, Some("kotlin"))
            .iter()
            .any(|s| s.name == "LoginViewModel"));
        assert!(
            extract_symbols("AndroidManifest.xml", xml, Some("android_xml"))
                .iter()
                .any(|s| s.kind == "activity")
        );
        assert!(extract_symbols("MainActivity.java", java, Some("java"))
            .iter()
            .any(|s| s.confidence == "tree_sitter"));
        assert!(extract_symbols("LoginViewModel.kt", kotlin, Some("kotlin"))
            .iter()
            .any(|s| s.confidence == "tree_sitter"));
    }

    #[test]
    fn extracts_rust_symbols_with_tree_sitter() {
        let rust = "pub struct Session {}\nimpl Session {\n pub fn is_expired(&self) -> bool { false }\n}\n";
        let symbols = extract_symbols("session.rs", rust, Some("rust"));
        assert!(symbols.iter().any(|s| s.name == "Session"));
        assert!(symbols.iter().any(|s| s.name == "is_expired"));
        assert!(symbols.iter().any(|s| s.confidence == "tree_sitter"));
    }

    #[test]
    fn token_estimator_is_not_char_div_four() {
        let text = "HTTPRequestParser.parseXML";
        assert_ne!(estimate_tokens(text, "gpt-4o"), (text.len() + 3) / 4);
    }

    #[test]
    fn structural_pattern_matches_pieces() {
        let pattern = StructuralPattern::parse("fun $NAME($$$ARGS)");
        assert!(pattern.matches("fun submit(name: String) {"));
    }
}
