use crate::PatchError;
use crate::ast::read_ast;
use crate::compiler::{Compiler, write};
use crate::messages::declared_selector;
use crate::variadic::va_list_names;
use core::fmt::Write as _;
use macho::Method;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::{env, fs, io};

/// Declarations of functions from macOS, each on a line of its own.
const HEADERS: [&str; 9] = [
    include_str!("../api/system/c_library.h"),
    include_str!("../api/system/posix.h"),
    include_str!("../api/system/dispatch.h"),
    include_str!("../api/system/lowest.h"),
    include_str!("../api/system/libraries.h"),
    FENV_H,
    include_str!("../api/system/frameworks.h"),
    include_str!("../api/xpatch_objc.h"),
    include_str!("../api/xpatch_cxx.h"),
];
const DATA_VARIABLE: &str = "XPATCH_DATA";
const DATA_DIRECTORY: &str = ".local/share/xpatch";
const FUNCTIONS_FILE: &str = "functions.h";
const METHODS_FILE: &str = "methods.txt";
const MESSAGE_MACRO: &str = " MESSAGE(\"";
/// How the types of an arm64 method describe a `va_list`.
const VA_LIST_ENCODING: char = '*';

/// What the optional arguments of a method look like to arm64 code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionalStyle {
    /// On the stack of the caller.
    Variadic,
    /// Behind the pointer of a `va_list`.
    List,
}

/// Whether a method takes something that could be a `va_list`.
#[must_use]
pub fn takes_list(method: &Method) -> bool {
    method.types.contains(VA_LIST_ENCODING)
}

/// The methods of macOS with optional arguments, by their selectors.
#[must_use]
pub fn optional_args_of_methods() -> BTreeMap<&'static str, OptionalStyle> {
    let System { functions, selectors, .. } = System::read();
    let style = |name| {
        let line: &str = functions.get(name)?;
        let list = line.contains("va_list").then_some(OptionalStyle::List);
        list.or_else(|| line.contains("...").then_some(OptionalStyle::Variadic))
    };
    selectors.into_iter().filter_map(|(selector, name)| Some((selector, style(name)?))).collect()
}

/// On x86_64, the plain names of these belong to old variants with other structs.
const CHANGED_NAMES: [&str; 25] = [
    "alphasort",
    "fdopendir",
    "fstat",
    "fstatat",
    "fstatfs",
    "ftw",
    "fts_children",
    "fts_close",
    "fts_open",
    "fts_read",
    "fts_set",
    "getfsstat",
    "getmntinfo",
    "glob",
    "lstat",
    "nftw",
    "opendir",
    "readdir",
    "readdir_r",
    "rewinddir",
    "scandir",
    "seekdir",
    "stat",
    "statfs",
    "telldir",
];
const CHANGED_SUFFIX: &str = "$INODE64";
/// On x86_64, the plain names of these behave like in old versions of macOS.
const EXTENDED_NAMES: [&str; 4] = ["fdopen", "fopen", "popen", "realpath"];
const EXTENDED_SUFFIX: &str = "$DARWIN_EXTSN";
const FLUSH_ENVIRONMENT: &str = "_FE_DFL_DISABLE_DENORMS_ENV";
const NATIVE_FLUSH_ENVIRONMENT: &str = "_FE_DFL_DISABLE_SSE_DENORMS_ENV";
/// See `lazy.c`.
const DYLD_LAZY_LOAD: &str = "_dyld_lazy_load";
pub const LAZY_LOAD: &str = "__xpatch_lazy_load";
const OWN_PREFIX: &str = "__xpatch_";
const FENV_H: &str = include_str!("../api/system/fenv.h");

/// Declarations of frameworks, which `xpatch fetch-declarations` creates.
#[derive(Default)]
struct Fetched {
    functions: String,
    methods: String,
}

static FETCHED: LazyLock<Fetched> = LazyLock::new(|| {
    let read = |name| fs::read_to_string(data_directory()?.join(name)).ok();
    match (read(FUNCTIONS_FILE), read(METHODS_FILE)) {
        (Some(functions), Some(methods)) => Fetched { functions, methods },
        _ => Fetched::default(),
    }
});

static NORETURN: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
    let functions = System::read().functions.into_iter();
    functions.filter(|(_, line)| line.contains("_Noreturn")).map(|(name, _)| name).collect()
});

#[must_use]
pub fn data_directory() -> Option<PathBuf> {
    let home = || Some(PathBuf::from(env::var_os("HOME")?).join(DATA_DIRECTORY));
    env::var_os(DATA_VARIABLE).map(PathBuf::from).or_else(home)
}

#[must_use]
pub fn has_fetched_declarations() -> bool {
    !FETCHED.functions.is_empty()
}

/// Stores the declarations for the next runs.
pub fn store_declarations(directory: &Path, functions: &str, methods: &str) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    fs::write(directory.join(FUNCTIONS_FILE), functions)?;
    fs::write(directory.join(METHODS_FILE), methods)
}

/// The name that native code uses for a function of macOS, if it is different on arm64.
#[must_use]
pub fn native_name(name: &str) -> Option<String> {
    let of = |names: &[&str], suffix: &str| names.contains(&name).then(|| name.to_owned() + suffix);
    of(&CHANGED_NAMES, CHANGED_SUFFIX).or_else(|| of(&EXTENDED_NAMES, EXTENDED_SUFFIX))
}

#[must_use]
pub fn x86_64_name(name: &str) -> Option<String> {
    if CHANGED_NAMES.contains(&name) {
        return Some(format!("{name}{CHANGED_SUFFIX}"));
    } else if name == FLUSH_ENVIRONMENT {
        return Some(NATIVE_FLUSH_ENVIRONMENT.to_string());
    }
    if name == DYLD_LAZY_LOAD {
        return Some(LAZY_LOAD.to_string());
    }
    let own = format!("{OWN_PREFIX}{name}");
    is_fenv(&own).then_some(own)
}

/// Functions of `<fenv.h>`, which `fenv.c` replaces.
#[must_use]
pub fn is_fenv(name: &str) -> bool {
    FENV_H.lines().filter_map(function_name).any(|function| function == name)
}

pub fn add_system_declarations(
    compiler: &Compiler,
    header: Option<&Path>,
    imports: &BTreeSet<&String>,
    selectors: &BTreeSet<&String>,
) -> Result<Option<PathBuf>, PatchError> {
    let nodes = header.map(|header| read_ast(compiler, header)).transpose()?.unwrap_or_default();
    let functions = || nodes.iter().filter(|node| node.kind == "FunctionDecl");
    let declared: BTreeSet<&str> = functions().map(|node| node.name.as_str()).collect();
    let declared_selectors: BTreeSet<&str> = functions().filter_map(declared_selector).collect();
    let system = System::read();

    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    let mut add = |name: &str| {
        // The part after `$` selects a variant.
        let base = name.split('$').next().unwrap_or(name);
        if let Some(line) = system.functions.get(base).filter(|_| !declared.contains(name)) {
            lines.insert(name.to_string(), line.replacen(base, name, 1));
        }
    };
    let methods = selectors.iter().filter_map(|&selector| {
        let name = system.selectors.get(selector.as_str())?;
        (!declared_selectors.contains(selector.as_str())).then_some(*name)
    });
    for name in imports.iter().map(|name| name.as_str()).chain(methods) {
        add(name);
        for list_variant in va_list_names(name) {
            add(&list_variant);
        }
    }
    if lines.is_empty() {
        return Ok(header.map(Path::to_path_buf));
    }

    let mut text = String::from("#pragma once\n#include <stdarg.h>\n#include <stdbool.h>\n");
    text.push_str("#include <stddef.h>\n#include \"xpatch.h\"\nstruct __xpatch_fenv;\n");
    if let Some(header) = header {
        let _ = writeln!(text, "#include \"{}\"", header.display());
    }
    for line in system.types.iter().copied().chain(lines.values().map(String::as_str)) {
        let _ = writeln!(text, "{line}");
    }
    let path = compiler.tmp.join("system.h");
    write(&path, &text)?;
    Ok(Some(path))
}

/// Whether a function of macOS never returns.
#[must_use]
pub fn is_noreturn(name: &str) -> bool {
    NORETURN.contains(name)
}

/// The declaration of a function of macOS.
#[must_use]
pub fn system_declaration(name: &str) -> Option<String> {
    System::read().functions.get(name).map(|line| (*line).to_string())
}

struct System {
    types: Vec<&'static str>,
    functions: BTreeMap<&'static str, &'static str>,
    selectors: BTreeMap<&'static str, &'static str>,
}

impl System {
    fn read() -> Self {
        let mut out =
            Self { types: Vec::new(), functions: BTreeMap::new(), selectors: BTreeMap::new() };
        let headers = [FETCHED.functions.as_str()].into_iter().chain(HEADERS);
        for line in headers.flat_map(str::lines) {
            if line.starts_with("typedef ") {
                out.types.push(line);
            } else if let Some(name) = function_name(line) {
                out.functions.insert(name, line);
                if let Some((_, rest)) = line.split_once(MESSAGE_MACRO) {
                    out.selectors.insert(rest.split('"').next().unwrap_or_default(), name);
                }
            }
        }
        out
    }
}

fn function_name(line: &str) -> Option<&str> {
    let is_declaration = line.ends_with(';') && !line.starts_with(['#', '/', ' ']);
    let (before, _) = line.split_once('(').filter(|_| is_declaration)?;
    before.rsplit([' ', '*']).next()
}

/// Methods whose arguments or results x86_64 passes in another way than arm64.
#[must_use]
pub fn system_methods() -> Vec<Method> {
    let methods = FETCHED.methods.lines().filter_map(|line| line.split_once(' '));
    methods
        .map(|(selector, types)| Method {
            selector: selector.to_string(),
            types: types.to_string(),
            function: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{System, add_system_declarations, system_methods};
    use crate::Compiler;
    use crate::ast::read_ast;
    use crate::messages::FORMAT_METHODS_C;
    use crate::type_encoding::Structs;
    use macho::Method;
    use std::collections::BTreeSet;

    #[test]
    fn all_declarations_are_valid() {
        let tmp = tempfile::tempdir().unwrap();
        let compiler = Compiler::new(tmp.path(), tmp.path()).unwrap();
        let system = System::read();
        let names: Vec<String> = system.functions.keys().map(ToString::to_string).collect();
        let selectors: Vec<String> = system.selectors.keys().map(ToString::to_string).collect();
        let (names, selectors) = (names.iter().collect(), selectors.iter().collect());
        let header = add_system_declarations(&compiler, None, &names, &selectors).unwrap();
        let nodes = read_ast(&compiler, &header.unwrap()).unwrap();
        let found: BTreeSet<_> = nodes.iter().map(|node| &node.name).collect();
        let missing: Vec<_> = names.iter().filter(|&name| !found.contains(name)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn methods_with_lists_are_defined() {
        let system = System::read();
        for name in system.selectors.values() {
            let list_variant = format!("{name}v");
            if system.functions.contains_key(list_variant.as_str()) {
                assert!(FORMAT_METHODS_C.contains(&format!("{list_variant}(")), "{list_variant}");
            }
        }
    }

    #[test]
    fn all_methods_can_be_read() {
        let mut structs = Structs::default();
        for Method { selector, types, .. } in system_methods() {
            let count = structs.method_types(&types).map(|types| types.len());
            assert_eq!(count, Some(selector.matches(':').count() + 3), "{selector} {types}");
        }
    }
}
