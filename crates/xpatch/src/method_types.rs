use crate::decode::decode_function;
use crate::libraries::Libraries;
use anyhow::Result;
use macho::{Image, Method};
use patch::{Compiler, Messages, OptionalStyle};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Where the types of functions and methods come from, other than the library itself.
#[derive(Debug, Clone, clap::Args)]
pub struct TypeSources {
    /// Read the declarations from this C header instead of signatures.h
    #[arg(long, alias = "sigs")]
    pub header: Option<PathBuf>,
    /// Read the types of Objective-C methods from another arm64 library, can be repeated
    #[arg(long, value_name = "LIBRARY")]
    pub types_from: Vec<PathBuf>,
    /// Call undeclared functions of macOS as if they only take and return integers, pointers and
    /// floating-point numbers, instead of stopping the build
    #[arg(long)]
    pub call_undeclared: bool,
}

pub fn find_messages(
    compiler: &Compiler,
    header: Option<PathBuf>,
    image: &Image,
    libraries: &Libraries,
    path: &Path,
    types_from: &[PathBuf],
) -> Result<Messages> {
    let used: BTreeSet<&String> = image.objc.selectors.values().collect();
    if used.is_empty() && image.objc.methods.is_empty() {
        return Ok(Messages { header, ..Messages::default() });
    }
    let mut others = patch::system_methods();
    others.extend(libraries.method_types(&used)?);
    let mut optional = BTreeSet::new();
    for library in read_libraries(image, libraries, path, types_from)? {
        for method in &library.objc.methods {
            if !used.contains(&method.selector) {
                continue;
            }
            if has_optional_args(&library, method)? {
                optional.insert(method.selector.clone());
            } else {
                others.push(Method { function: None, ..method.clone() });
            }
        }
    }
    others.retain(|method| used.contains(&method.selector) && !optional.contains(&method.selector));
    let messages =
        Messages::find(compiler, header.as_deref(), &image.objc.methods, &others, &used)?;
    optional.retain(|name| !messages.has_types(name));
    for method in &image.objc.methods {
        if method.function.is_some_and(|start| messages.is_undeclared(start))
            && has_optional_args(image, method)?
        {
            optional.insert(method.selector.clone());
        }
    }
    for selector in &optional {
        eprintln!(
            "warning: `{selector}` seems to have optional arguments, declare it with MESSAGE in \
             signatures.h"
        );
    }
    Ok(messages)
}

/// The selectors of methods in the library that take optional arguments in the same way as those of
/// macOS with the same name.
pub fn methods_like_macos(image: &Image) -> Result<BTreeSet<&String>> {
    let styles = patch::optional_args_of_methods();
    let mut out = BTreeSet::new();
    for method in &image.objc.methods {
        let Some(style) = styles.get(method.selector.as_str()) else {
            continue;
        };
        let is_same = match style {
            OptionalStyle::Variadic => has_optional_args(image, method)?,
            OptionalStyle::List => patch::takes_list(method),
        };
        if is_same {
            out.insert(&method.selector);
        }
    }
    Ok(out)
}

/// Reads the given libraries and all others that come with the program.
fn read_libraries(
    image: &Image,
    libraries: &Libraries,
    path: &Path,
    types_from: &[PathBuf],
) -> Result<Vec<Image>> {
    let path = libraries.canonical_path(path)?;
    let mut seen = BTreeSet::from([path.clone()]);
    let mut out = Vec::new();
    let mut next = linked_libraries(image, &path);
    for path in types_from {
        let path = libraries.canonical_path(path)?;
        if seen.insert(path.clone()) {
            let library = libraries.load(&path)?;
            next.extend(linked_libraries(&library, &path));
            out.push(library);
        }
    }
    while let Some(path) = next.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        match libraries.load(&path) {
            Ok(library) => {
                next.extend(linked_libraries(&library, &path));
                out.push(library);
            }
            Err(error) => eprintln!("note: cannot read the types of methods: {error:#}"),
        }
    }
    Ok(out)
}

/// Names like `@rpath/A.framework/A` are relative to a directory that the library is in, or to the
/// one with the frameworks of an app. The libraries of macOS have absolute names.
fn linked_libraries(image: &Image, path: &Path) -> Vec<PathBuf> {
    let names = image.linkage.libraries.iter().map(|library| &library.name);
    let relative = names.filter_map(|name| name.strip_prefix('@')?.split_once('/'));
    relative
        .filter_map(|(_, name)| {
            let mut candidates = path.ancestors().skip(1).flat_map(|directory| {
                [directory.join(name), directory.join(FRAMEWORKS_DIRECTORY).join(name)]
            });
            candidates.find(|candidate| candidate.is_file())?.canonicalize().ok()
        })
        .collect()
}

/// The types do not tell that there are optional arguments. They are always on the stack, where
/// other methods only have arguments if there are too many for the registers.
fn has_optional_args(library: &Image, method: &Method) -> Result<bool> {
    let args = method.selector.matches(':').count() + IMPLICIT_ARGS;
    match method.function {
        Some(start) if args <= REGISTER_ARGS && library.is_function(start) => {
            Ok(abi::uses_caller_stack(&decode_function(library, start)?))
        }
        _ => Ok(false),
    }
}

const FRAMEWORKS_DIRECTORY: &str = "Frameworks";
/// The object and the selector.
const IMPLICIT_ARGS: usize = 2;
const REGISTER_ARGS: usize = 8;
