use crate::libraries::{Libraries, file_name};
use anyhow::{Context, Result, bail, ensure};
use macho::Image;
use patch::{Compiler, PatchSpec, load_patches};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Creates a patch that only calls the original function.
pub fn cmd_new(
    libraries: &Libraries,
    library: &Path,
    function: &str,
    name: Option<&str>,
    directory: &Path,
) -> Result<()> {
    let (image, hashes) = libraries.load_with_hashes(library)?;
    let hash = hashes[&find_function(&image, &hashes, function)?];
    let name = match name {
        Some(name) => name,
        None if image.exports.contains_key(function) => function,
        None => bail!("choose a name for this function with --name"),
    };
    let is_exported = image.exports.contains_key(name);
    let count = hashes.values().filter(|&&other| other == hash).count();
    ensure!(is_exported || count == 1, "{count} functions of this library are identical");
    let declaration = patch::system_declaration(name);
    let signature = declaration.unwrap_or_else(|| format!("void {name}(void);"));
    let path = directory.join(format!("{name}.c"));
    let mut file =
        fs::File::create_new(&path).with_context(|| format!("create {}", path.display()))?;
    file.write_all(template(&file_name(library)?, name, hash, &signature).as_bytes())?;
    println!("{}", path.display());
    if patch::system_declaration(name).is_none() {
        eprintln!("note: the parameters of {name} are not known, write them in the patch");
        if is_exported {
            eprintln!("note: also declare it in {}", directory.join("signatures.h").display());
        }
    }
    Ok(())
}

/// The function can be a name, a hash or an address.
fn find_function(image: &Image, hashes: &BTreeMap<u64, u64>, function: &str) -> Result<u64> {
    let exported = image.exports.get(function).copied();
    let from_address = || u64::from_str_radix(function.strip_prefix("0x")?, 16).ok();
    let from_hash = || {
        let hash = u64::from_str_radix(function, 16).ok()?;
        hashes.iter().find(|&(_, &other)| other == hash).map(|(&addr, _)| addr)
    };
    let addr = exported.or_else(from_address).or_else(from_hash);
    addr.filter(|addr| hashes.contains_key(addr))
        .with_context(|| format!("there is no function {function}, see `xpatch list`"))
}

fn template(library: &str, name: &str, hash: u64, signature: &str) -> String {
    let signature = signature.trim_end_matches(';');
    let original = signature.replacen(name, &format!("original_{name}"), 1);
    let returns = if signature.starts_with("void ") && !signature.starts_with("void *") {
        ""
    } else {
        "return "
    };
    let args = argument_names(signature).join(", ");
    format!(
        "#include \"xpatch.h\"\n\n\
         PATCH(\"{library}\", \"{name}\", \"{hash:016x}\");\n\n\
         {original};\n\n\
         {signature} {{\n    {returns}original_{name}({args});\n}}\n"
    )
}

fn argument_names(signature: &str) -> Vec<&str> {
    let params = signature.split_once('(').map_or("", |(_, params)| params);
    let params = params.rsplit_once(')').map_or("", |(params, _)| params);
    let names = params.split(',').map(str::trim).filter(|param| !matches!(*param, "" | "void"));
    names.filter_map(|param| param.rsplit([' ', '*']).next()).collect()
}

/// Compares the patches with the libraries, and adds the hashes of changed functions if the user
/// has reviewed them.
pub fn cmd_check(
    libraries: &Libraries,
    directory: &Path,
    paths: &[PathBuf],
    accept: bool,
) -> Result<()> {
    let tmp = TempDir::new().context("create temp directory")?;
    let compiler = Compiler::new(tmp.path(), directory)?;
    let patches = load_patches(&compiler)?;
    let names: BTreeSet<&str> = patches.iter().map(|patch| patch.library.as_str()).collect();
    let mut outdated = 0;
    for library in names {
        let own = paths.iter().find(|path| file_name(path).is_ok_and(|name| name == library));
        let path = own.cloned().or_else(|| libraries.find(library));
        let path = path.with_context(|| format!("where is {library}? Add its path"))?;
        let (image, hashes) = libraries.load_with_hashes(&path)?;
        for patch in patches.iter().filter(|patch| patch.library == library) {
            outdated += usize::from(!check(patch, &image, &hashes, accept)?);
        }
    }
    ensure!(outdated == 0, "patches that do not fit: {outdated}");
    Ok(())
}

fn check(
    patch: &PatchSpec,
    image: &Image,
    hashes: &BTreeMap<u64, u64>,
    accept: bool,
) -> Result<bool> {
    let PatchSpec { library, function, .. } = patch;
    let exported = image.exports.get(function).and_then(|addr| hashes.get(addr));
    let fits = match exported {
        Some(hash) => patch.hashes.contains(hash),
        None => hashes.values().filter(|hash| patch.hashes.contains(hash)).count() == 1,
    };
    match exported {
        _ if fits => println!("{library} {function}: unchanged"),
        Some(&hash) if accept => {
            add_hash(patch, hash)?;
            println!("{library} {function}: added {hash:016x}");
            return Ok(true);
        }
        Some(hash) => println!("{library} {function}: changed, now {hash:016x}"),
        None => println!("{library} {function}: not found"),
    }
    Ok(fits)
}

fn add_hash(patch: &PatchSpec, hash: u64) -> Result<()> {
    let text = fs::read_to_string(&patch.path)?;
    let last = patch.hashes.last().map(|last| format!("\"{last:016x}\"")).unwrap_or_default();
    let new = text.replacen(&last, &format!("{last}, \"{hash:016x}\""), 1);
    ensure!(new != text, "{}: the hash {last} is not in the file", patch.path.display());
    fs::write(&patch.path, new).with_context(|| format!("write {}", patch.path.display()))
}

#[cfg(test)]
mod tests {
    use super::template;

    #[test]
    fn new_patch_calls_the_original_function() {
        let signature = "char *getcwd(char *buffer, size_t size);";
        let expected = r#"#include "xpatch.h"

PATCH("libsystem_c.dylib", "getcwd", "00000000000000ff");

char *original_getcwd(char *buffer, size_t size);

char *getcwd(char *buffer, size_t size) {
    return original_getcwd(buffer, size);
}
"#;
        assert_eq!(template("libsystem_c.dylib", "getcwd", 0xff, signature), expected);
    }
}
