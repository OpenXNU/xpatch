use crate::libraries::Libraries;
use anyhow::{Context, Result, bail};
use macho::{Image, NativeFile};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

struct Library<'a> {
    path: &'a Path,
    image: Image,
    /// Enums that native code stores in a different way, also those from other libraries.
    enums: BTreeSet<String>,
}

/// Finds native files that can exchange such enums with the translated libraries.
pub fn cmd_check_native(
    files: &Libraries,
    libraries: &[PathBuf],
    native: &[PathBuf],
) -> Result<()> {
    let mut translated = Vec::new();
    for path in libraries {
        let (image, _) = files.load_with_hashes(path)?;
        let enums = image.swift.fixed_enums.iter().cloned().collect();
        translated.push(Library { path, image, enums });
    }
    follow_imports(&mut translated);

    let mut found = 0;
    for path in native {
        let data = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let file = NativeFile::parse(&data).with_context(|| format!("parse {}", path.display()))?;
        for library in &translated {
            if !library.enums.is_empty() && uses(&file.imports, &library.image.exports) {
                found += 1;
                print_user(path, library.path, &library.enums);
            }
            if !file.fixed_enums.is_empty() && uses(&library.image.imports(), &file.exports) {
                found += 1;
                print_user(library.path, path, &file.fixed_enums);
            }
        }
    }
    if found > 0 {
        bail!("native code stores these enums in a different way, translate it as well");
    }
    println!("no native file uses enums that are stored in a different way");
    Ok(())
}

/// A type of a library can contain enums from the libraries that it uses.
fn follow_imports(libraries: &mut [Library<'_>]) {
    let imports: Vec<_> = libraries.iter().map(|library| library.image.imports()).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (user, imports) in imports.iter().enumerate() {
            for used in 0..libraries.len() {
                if !libraries[used].enums.is_subset(&libraries[user].enums)
                    && uses(imports, &libraries[used].image.exports)
                {
                    let enums = libraries[used].enums.clone();
                    libraries[user].enums.extend(enums);
                    changed = true;
                }
            }
        }
    }
}

fn print_user<'a>(user: &Path, library: &Path, enums: impl IntoIterator<Item = &'a String>) {
    println!("{} uses {}:", user.display(), library.display());
    enums.into_iter().for_each(|name| println!("  {name}"));
}

fn uses(imports: &BTreeSet<String>, exports: &BTreeMap<String, u64>) -> bool {
    imports.iter().any(|name| name.starts_with(macho::MANGLED_PREFIX) && exports.contains_key(name))
}
