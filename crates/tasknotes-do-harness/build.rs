//! Brings the core's integration tests (`crates/tasknotes-core/tests/*.rs`)
//! into the harness, so each runs inside a Durable Object.
//!
//! `#[test]` functions only exist in a test build, and a test build cannot
//! run inside workerd. This copies each test file into `OUT_DIR` with three
//! changes, on the same lines, so a failure points at the original line:
//! `#[test]` is taken out, each test function becomes `pub(crate)`, and
//! `mod support;` becomes `use crate::support;`. Inner attributes are
//! blanked. A list of the file's tests is added at its end.
//!
//! A test marked `#[cfg(not(target_arch = "wasm32"))]` only runs on a file:
//! the compiler drops it here, and so does the list. A whole file marked
//! that way (`#![cfg(...)]`) is left out. `conformance.rs` has its own run.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use syn::spanned::Spanned;
use syn::{Attribute, Item};

fn main() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tasknotes-core/tests");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("core-tests");
    fs::create_dir_all(&out).unwrap();
    println!("cargo:rerun-if-changed={}", tests.display());

    let mut files: Vec<PathBuf> = fs::read_dir(&tests)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    files.sort();

    let mut registry = String::new();
    let mut lists = Vec::new();
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        if name == "conformance" || !wanted(&name) {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        let file = syn::parse_file(&source).unwrap_or_else(|e| panic!("{name}: {e}"));
        if file.attrs.iter().any(native_only) {
            continue;
        }
        let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();
        for attr in &file.attrs {
            let (start, end) = (attr.span().start().line, attr.span().end().line);
            for line in &mut lines[start - 1..end] {
                line.clear();
            }
        }
        let mut found = Vec::new();
        collect(&file.items, "", &mut lines, &mut found);
        for line in &mut lines {
            if line.trim() == "mod support;" {
                *line = line.replace("mod support;", "use crate::support;");
            }
        }
        let mut text = lines.join("\n");
        text.push_str("\n\npub(crate) const TESTS: &[(&str, fn())] = &[\n");
        for test in &found {
            writeln!(text, "    (\"{test}\", {test}),").unwrap();
        }
        text.push_str("];\n");
        let copy = out.join(format!("{name}.rs"));
        fs::write(&copy, text).unwrap();
        writeln!(
            registry,
            "#[allow(dead_code, unused_imports, unused_variables, clippy::all)]\n\
             pub mod {name} {{ include!({copy:?}); }}"
        )
        .unwrap();
        lists.push(name);
    }
    registry.push_str("\n/// One file's tests, by name.\npub type Tests = &'static [(&'static str, fn())];\n\npub const FILES: &[(&str, Tests)] = &[\n");
    for name in &lists {
        writeln!(registry, "    (\"{name}\", {name}::TESTS),").unwrap();
    }
    registry.push_str("];\n");
    fs::write(out.join("registry.rs"), registry).unwrap();
}

/// Finds the test functions in `items`, rewriting their lines.
fn collect(items: &[Item], prefix: &str, lines: &mut [String], found: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Fn(function) if function.attrs.iter().any(is_test) => {
                if function.attrs.iter().any(native_only) {
                    continue;
                }
                for attr in function.attrs.iter().filter(|a| is_test(a)) {
                    let line = &mut lines[attr.span().start().line - 1];
                    *line = line.replacen("#[test]", "", 1);
                }
                let ident = function.sig.ident.to_string();
                let line = &mut lines[function.sig.fn_token.span.start().line - 1];
                let plain = format!("fn {ident}(");
                assert!(
                    line.contains(&plain),
                    "{ident}: `fn {ident}(` is not on one line"
                );
                *line = line.replacen(&plain, &format!("pub(crate) fn {ident}("), 1);
                found.push(format!("{prefix}{ident}"));
            }
            Item::Mod(module) => {
                if module.attrs.iter().any(native_only) {
                    continue;
                }
                if let Some((_, inner)) = &module.content {
                    let line = &mut lines[module.mod_token.span.start().line - 1];
                    let ident = module.ident.to_string();
                    let plain = format!("mod {ident}");
                    if !line.contains("pub") && line.contains(&plain) {
                        *line = line.replacen(&plain, &format!("pub(crate) mod {ident}"), 1);
                    }
                    collect(inner, &format!("{prefix}{ident}::"), lines, found);
                }
            }
            _ => {}
        }
    }
}

/// `CORE_TESTS=links,notes` builds only those files (while working on them).
fn wanted(name: &str) -> bool {
    println!("cargo:rerun-if-env-changed=CORE_TESTS");
    match std::env::var("CORE_TESTS") {
        Ok(only) if !only.is_empty() => only.split(',').any(|file| file == name),
        _ => true,
    }
}

fn is_test(attr: &Attribute) -> bool {
    attr.path().is_ident("test")
}

/// `#[cfg(not(target_arch = "wasm32"))]`, or any `cfg` that names wasm32.
fn native_only(attr: &Attribute) -> bool {
    attr.path().is_ident("cfg") && quote_tokens(attr).contains("wasm32")
}

fn quote_tokens(attr: &Attribute) -> String {
    match &attr.meta {
        syn::Meta::List(list) => list.tokens.to_string(),
        _ => String::new(),
    }
}
