//! Compiles the catalogue (`words/en.toml`, `words/fr.toml`) into Rust
//! (`src/compile.rs`, shared with the tests). What the files disagree on
//! stops the build, the file and the key named.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "runs at build time, where a panic stops the build with its message"
)]

#[path = "src/compile.rs"]
mod compile;

use std::path::PathBuf;

fn main() {
    let dir = PathBuf::from(env("CARGO_MANIFEST_DIR")).join("words");
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut files = Vec::new();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    paths.sort();
    for path in paths {
        println!("cargo::rerun-if-changed={}", path.display());
        let name = format!(
            "words/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| fail(&format!("{name}: {e}")));
        files.push(compile::File { name, text });
    }
    let rust = compile::compile(&files).unwrap_or_else(|why| fail(&why));
    let out = PathBuf::from(env("OUT_DIR")).join("words.rs");
    std::fs::write(&out, rust).unwrap_or_else(|e| fail(&format!("{}: {e}", out.display())));
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fail(&format!("{name} is not set")))
}

fn fail(why: &str) -> ! {
    eprintln!("owl-words: {why}");
    std::process::exit(1)
}
