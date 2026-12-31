//! Creates declarations of macOS functions from the source of the objc2 framework crates.

mod collect;
mod fetch;
mod methods;
mod types;

use anyhow::{Context, Result};
use collect::{Collector, Crate};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use types::{Records, Types};

pub struct Declarations {
    /// A C header.
    pub functions: String,
    /// A selector and the types of its method on each line.
    pub methods: String,
}

/// Downloads the crates and reads them.
pub fn create() -> Result<Declarations> {
    let tmp = tempfile::tempdir().context("create temp directory")?;
    fetch::fetch(tmp.path())?;
    let crates: Vec<Crate> =
        list(tmp.path())?.iter().map(|path| read_crate(path)).collect::<Result<_>>()?;
    let types = Types::new(&crates);
    let functions = write_functions(&types, &crates)?;
    Ok(Declarations { functions, methods: methods::write(&types, &crates) })
}

fn list(directory: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(directory)?;
    let mut paths: Vec<PathBuf> = entries.map(|entry| Ok(entry?.path())).collect::<Result<_>>()?;
    paths.sort();
    Ok(paths)
}

fn read_crate(path: &Path) -> Result<Crate> {
    let mut collector = Collector::default();
    let mut directories = vec![path.join("src")];
    while let Some(directory) = directories.pop() {
        for entry in list(&directory)? {
            if entry.is_dir() {
                directories.push(entry);
            } else if entry.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&entry)?;
                let file = syn::parse_file(&text).with_context(|| entry.display().to_string())?;
                collector.read(&file)?;
            }
        }
    }
    Ok(collector.finish())
}

/// Leaves out functions with unknown types.
fn write_functions(types: &Types<'_>, crates: &[Crate]) -> Result<String> {
    let mut lines: BTreeMap<&str, String> = BTreeMap::new();
    let mut records = Records::default();
    for (i, found) in crates.iter().enumerate() {
        for (name, signature) in &found.functions {
            if signature.variadic.is_some() || lines.contains_key(name.as_str()) {
                continue;
            }
            if let Some(line) = types.declaration(i, name, signature) {
                records.add_all(types, &line.records).context("struct without fields")?;
                lines.insert(name, line.text);
            }
        }
    }
    let lines: Vec<String> = lines.into_values().collect();
    Ok(format!("{}{}\n", records.definitions, lines.join("\n")))
}
