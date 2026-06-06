# ACE Stage 3 Tree-Sitter Integration Report

## 1. Summary

Stage 3 integrates real tree-sitter grammar crates for the first three requested languages:

- Rust via `tree-sitter-rust`
- Java via `tree-sitter-java`
- Kotlin via `tree-sitter-kotlin`

The previous structural parser remains as fallback for languages without a tree-sitter crate in this stage.

## 2. Dependency Versions

The chosen versions share the `tree-sitter 0.22` API line so Kotlin stays compatible:

```toml
tree-sitter = "0.22.6"
tree-sitter-java = "0.21.0"
tree-sitter-kotlin = "0.3.8"
tree-sitter-rust = "0.21.2"
```

The reason for using the 0.22 line is `tree-sitter-kotlin 0.3.8`, which depends on `tree-sitter >= 0.21, < 0.23`.

## 3. Implementation

Main code:

```text
src/main.rs
```

New parser path:

```text
extract_symbols
  -> extract_symbols_tree_sitter for rust/java/kotlin
  -> extract_symbols_structural fallback for other languages
```

Tree-sitter functions added:

```text
extract_symbols_tree_sitter
walk_tree_sitter
tree_sitter_symbol
tree_sitter_node_name
```

Confidence values:

```text
tree_sitter         Real tree-sitter grammar extraction
structural_parser  Fallback structural extraction
```

## 4. Extracted Symbol Kinds

Rust:

```text
function_item  -> function
struct_item    -> struct
enum_item      -> enum
trait_item     -> trait
mod_item       -> module
```

Java:

```text
class_declaration       -> class
interface_declaration   -> interface
enum_declaration        -> enum
record_declaration      -> class
method_declaration      -> method
constructor_declaration -> method
```

Kotlin:

```text
class_declaration    -> class
object_declaration   -> object
function_declaration -> function
```

## 5. Verification

Format:

```bash
cargo fmt --check
```

Tests:

```bash
cargo test
```

Observed:

```text
running 4 tests
test tests::extracts_java_kotlin_android_symbols ... ok
test tests::extracts_rust_symbols_with_tree_sitter ... ok
test tests::structural_pattern_matches_pieces ... ok
test tests::token_estimator_is_not_char_div_four ... ok
```

Index:

```bash
cargo run -- --repo . index
```

Observed:

```json
{
  "files_indexed": 16,
  "symbols_indexed": 202
}
```

Tree-sitter symbol check:

```bash
cargo run -- --repo . find-symbol extract_symbols --limit 20
```

Observed result includes Rust symbols from `src/main.rs` with:

```json
{
  "confidence": "tree_sitter",
  "language": "rust",
  "path": "src/main.rs"
}
```

## 6. Notes

The first `cargo search --registry crates-io` attempts failed because direct `index.crates.io` DNS resolution was unavailable in the sandbox. Actual dependency resolution and downloads succeeded through the configured `rsproxy-sparse` registry during `cargo test`.

## 7. Next Steps

Recommended next parser work:

1. Add tree-sitter queries instead of direct node-kind matching.
2. Add tree-sitter adapters for Python, TypeScript, JavaScript, Go, and XML.
3. Use tree-sitter byte ranges for precise signature/body ranges.
4. Add fixture repositories for Java, Kotlin, and Rust CLI-level golden tests.
