use crate::compiler::{Compiler, X86_64_TARGET, run};
use crate::object_file::ObjectFile;
use crate::{PatchError, original_symbol};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchKind {
    C,
    Rust,
}

#[derive(Debug, Clone)]
pub struct PatchSpec {
    pub path: PathBuf,
    pub kind: PatchKind,
    pub library: String,
    pub function: String,
    pub hashes: Vec<u64>,
    pub calls_original: bool,
}

/// The patches of all libraries.
pub fn load_patches(compiler: &Compiler) -> Result<Vec<PatchSpec>, PatchError> {
    let dir = &compiler.patch_dir;
    let entries = fs::read_dir(dir)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|e| PatchError::new(dir, e.to_string()))?;
    let mut paths: Vec<PathBuf> = entries.iter().map(fs::DirEntry::path).collect();
    paths.sort();
    let patches = paths.iter().filter_map(|path| Some((path, patch_kind(path)?)));
    patches.map(|(path, kind)| load_patch(compiler, path, kind)).collect()
}

pub fn patches_of(
    compiler: &Compiler,
    library: &str,
) -> Result<BTreeMap<String, PatchSpec>, PatchError> {
    let mut patches = BTreeMap::new();
    for spec in load_patches(compiler)?.into_iter().filter(|spec| spec.library == library) {
        let (name, path) = (spec.function.clone(), spec.path.clone());
        if patches.insert(name.clone(), spec).is_some() {
            return Err(PatchError::new(path, format!("duplicate patch for {name}")));
        }
    }
    Ok(patches)
}

fn patch_kind(path: &Path) -> Option<PatchKind> {
    match path.extension()?.to_str()? {
        "c" => Some(PatchKind::C),
        "rs" => Some(PatchKind::Rust),
        _ => None,
    }
}

fn load_patch(compiler: &Compiler, path: &Path, kind: PatchKind) -> Result<PatchSpec, PatchError> {
    let out = compiler.tmp.join("patch_info.o");
    let mut cmd = match kind {
        PatchKind::C => {
            let mut cmd = compiler.clang(X86_64_TARGET);
            cmd.args(["-DXPATCH_INFO", "-c"]);
            cmd
        }
        PatchKind::Rust => {
            let mut cmd = compiler.rustc()?;
            cmd.args(["--cfg=xpatch_info", "--emit=obj"]);
            cmd
        }
    };
    run(cmd.arg(path).arg("-o").arg(&out)).map_err(|e| PatchError::new(path, e.reason))?;
    let object = ObjectFile::read(&out)?;

    let info = String::from_utf8_lossy(&object.info);
    let mut words = info.split('\0').filter(|word| !word.is_empty());
    let (Some(library), Some(function)) = (words.next(), words.next()) else {
        return Err(PatchError::new(path, "missing PATCH(library, function, hash)"));
    };
    let hashes =
        words.map(|word| parse_hash(path, function, word)).collect::<Result<Vec<_>, _>>()?;
    if hashes.is_empty() {
        return Err(PatchError::new(path, format!("the hash of {function} is missing")));
    }
    Ok(PatchSpec {
        path: path.to_path_buf(),
        kind,
        library: library.to_string(),
        function: function.to_string(),
        hashes,
        calls_original: object.undefined.contains(&original_symbol(function)),
    })
}

fn parse_hash(path: &Path, function: &str, word: &str) -> Result<u64, PatchError> {
    u64::from_str_radix(word, 16).map_err(|_| {
        PatchError::new(path, format!("'{word}' is not a hash of {function}, see `xpatch list`"))
    })
}

const FUNCTION_PREFIX: &str = "function_";
const HASH_DIGITS: usize = 16;

#[must_use]
pub fn function_name(hash: u64) -> String {
    format!("{FUNCTION_PREFIX}{hash:016x}")
}

pub(crate) fn is_function_name(name: &str) -> bool {
    name.strip_prefix(FUNCTION_PREFIX).is_some_and(|hash| {
        hash.len() == HASH_DIGITS && hash.bytes().all(|b| b.is_ascii_hexdigit())
    })
}
