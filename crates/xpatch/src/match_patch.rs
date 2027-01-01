use crate::decode::decode_function;
use crate::libraries::{Libraries, file_name};
use crate::method_types::{TypeSources, find_messages, methods_like_macos};
use crate::unsupported;
use abi::DecodedFn;
use anyhow::{Result, bail};
use arm64::INSN_BYTES;
use macho::{Image, Send, SendVariant};
use patch::{Compiler, Messages, Names, PatchSpec, ResolvedAbis, Variant};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// No library uses these addresses.
const TYPED_SENDS_START: u64 = 1 << 50;

pub struct Prepared {
    pub lib_name: String,
    pub image: Image,
    pub decoded: BTreeMap<u64, DecodedFn>,
    pub places: BTreeMap<String, u64>,
    pub hashes: BTreeMap<u64, u64>,
    pub untyped_exports: BTreeMap<String, u64>,
    /// Functions of other translated files, by the address of their stub.
    pub shared_imports: BTreeMap<u64, String>,
    /// The ones of them that never return.
    pub noreturn: BTreeSet<u64>,
    /// Undeclared functions of macOS, by the address of their stub.
    pub guessed_imports: BTreeMap<u64, String>,
    pub unexported: BTreeMap<u64, String>,
    pub patches: BTreeMap<String, PatchSpec>,
    pub abis: ResolvedAbis,
    /// Classes use different types for them, but all calls work.
    pub simple_selectors: BTreeSet<String>,
}

pub fn prepare(
    compiler: &Compiler,
    libraries: &Libraries,
    lib_path: &Path,
    types: &TypeSources,
    trap_unsupported: bool,
    change_image: impl FnOnce(&mut Image) -> Result<()>,
) -> Result<Prepared> {
    let (mut image, fps) = libraries.load_with_hashes(lib_path)?;
    change_image(&mut image)?;
    unsupported::check(&image, trap_unsupported)?;
    let lib_name = file_name(lib_path)?;
    let patches = patch::patches_of(compiler, &lib_name)?;
    let is_untyped = |name: &String| image.is_swift_function(name) && !patches.contains_key(name);
    let (mut untyped_exports, places) = match_patches(&image, &fps, &patches)?
        .into_iter()
        .partition::<BTreeMap<_, _>, _>(|(name, _)| is_untyped(name));

    use_x86_64_names(&mut image);
    let mut needed = typed_functions(&image, &places);
    let header = patch::find_header(compiler, types.header.as_deref())?;
    let header = add_system_declarations(
        compiler,
        header.as_deref(),
        &image,
        &places,
        libraries.has_translated_macos(),
    )?;
    let messages = find_messages(compiler, header, &image, libraries, lib_path, &types.types_from)?;
    needed.extend(messages.functions().into_iter().chain(messages.methods.values()).cloned());
    let mut unexported: BTreeMap<u64, String> =
        fps.iter().map(|(&start, &hash)| (start, patch::function_name(hash))).collect();
    let names = unexported.values().cloned().collect();
    let sends = messages.functions();
    let optional = optional_types(&image, &needed, &patches, types.call_undeclared);
    let names = Names { needed: &needed, optional: &optional, unexported: &names };
    let abis = patch::resolve_abis(compiler, messages.header.as_deref(), &patches, &names, &sends)?;
    // The header of macOS declares functions whose arguments are only known to their callers.
    let may_be_unknown =
        |name: &str| libraries.has_translated_macos() && image.exports.contains_key(name);
    let is_declared = |name: &str| {
        let abi = abis.funcs.get(name);
        abi.is_some_and(|abi| !may_be_unknown(name) || abi.has_known_args())
    };
    let is_undeclared = |name: &str| optional.contains(name) && !is_declared(name);
    let (undeclared, places) =
        places.into_iter().partition::<BTreeMap<_, _>, _>(|(name, _)| is_undeclared(name));
    untyped_exports.extend(undeclared);
    let imports = image.stubs.clone().into_iter().filter(|(_, name)| is_undeclared(name));
    let (shared_imports, guessed_imports): (BTreeMap<_, _>, _) =
        imports.partition(|(_, name)| image.foreign_imports.contains(name));
    let never_returns = |&(_, name): &(&u64, &String)| patch::is_noreturn(name);
    let noreturn = shared_imports.iter().filter(never_returns).map(|(&addr, _)| addr).collect();
    add_typed_sends(&mut image, &messages);
    let named: BTreeSet<u64> = places.values().copied().collect();
    unexported.retain(|start, name| abis.funcs.contains_key(name) && !named.contains(start));
    for (start, name) in messages.methods {
        if !named.contains(&start) {
            unexported.entry(start).or_insert(name);
        }
    }
    Ok(Prepared {
        lib_name,
        decoded: decode_functions(&image)?,
        image,
        places,
        hashes: fps,
        untyped_exports,
        shared_imports,
        noreturn,
        guessed_imports,
        unexported,
        patches,
        abis,
        simple_selectors: messages.simple,
    })
}

/// Functions whose declaration has to be known.
fn typed_functions(image: &Image, places: &BTreeMap<String, u64>) -> BTreeSet<String> {
    let retains = image.retain_stubs();
    let is_typed = |(addr, name): &(&u64, &String)| {
        Send::from_symbol(name).is_none()
            && !image.is_swift_function(name)
            && !retains.contains_key(addr)
    };
    let stubs = image.stubs.iter().filter(is_typed).map(|(_, name)| name);
    places.keys().chain(stubs).cloned().collect()
}

/// Functions that work without a declaration: the ones that translated files call from each other,
/// and all others if the user wants that.
fn optional_types(
    image: &Image,
    needed: &BTreeSet<String>,
    patches: &BTreeMap<String, PatchSpec>,
    call_undeclared: bool,
) -> BTreeSet<String> {
    let is_optional = |name: &&String| {
        let is_known = image.exports.contains_key(*name) || call_undeclared;
        (is_known && !patches.contains_key(*name)) || image.foreign_imports.contains(*name)
    };
    needed.iter().filter(is_optional).cloned().collect()
}

fn use_x86_64_names(image: &mut Image) {
    image.bind_plain_retains();
    for name in image.imports() {
        if let Some(new_name) = patch::x86_64_name(&name)
            && !image.exports.contains_key(&name)
            && !image.foreign_imports.contains(&name)
        {
            image.rename_import(&name, &new_name);
        }
    }
}

fn add_system_declarations(
    compiler: &Compiler,
    header: Option<&Path>,
    image: &Image,
    places: &BTreeMap<String, u64>,
    is_macos: bool,
) -> Result<Option<PathBuf>> {
    let from_macos =
        |name: &&String| !places.contains_key(*name) && !image.foreign_imports.contains(*name);
    // Native libraries call the functions of translated ones.
    let own = places.keys().filter(|_| is_macos);
    let own_main = image.exports.keys().filter(|name| image.is_main(name));
    let imports = image.stubs.values().filter(from_macos).chain(own_main).chain(own).collect();
    let methods = image.objc.methods.iter().filter(|method| method.function.is_some());
    let own: BTreeSet<&String> = methods.map(|method| &method.selector).collect();
    let mut selectors = methods_like_macos(image)?;
    selectors.extend(image.objc.selectors.values().filter(|name| !own.contains(name)));
    Ok(patch::add_system_declarations(compiler, header, &imports, &selectors)?)
}

/// Pretends that there is a stub for each selector whose types are known.
fn add_typed_sends(image: &mut Image, messages: &Messages) {
    let mut free = TYPED_SENDS_START;
    let mut add = |send, function: &str| {
        let addr = free;
        image.stubs.insert(addr, patch::send_name(send, function));
        free += INSN_BYTES;
        addr
    };
    for (selector, function) in &messages.selectors {
        for send in Send::ALL {
            image.objc.typed_sends.insert((send, selector.clone()), add(send, function));
        }
    }
    for (selector, variants) in &messages.variants {
        for Variant { types, function } in variants {
            image.objc.send_variants.push(SendVariant {
                selector: selector.clone(),
                types: types.clone(),
                to_object: add(Send::ToObject, function),
                to_super: add(Send::ToSuper, function),
            });
        }
    }
}

fn decode_functions(image: &Image) -> Result<BTreeMap<u64, DecodedFn>> {
    image.functions.par_iter().map(|&start| Ok((start, decode_function(image, start)?))).collect()
}

fn match_patches(
    image: &Image,
    fps: &BTreeMap<u64, u64>,
    patches: &BTreeMap<String, PatchSpec>,
) -> Result<BTreeMap<String, u64>> {
    let mut places: BTreeMap<String, u64> = image
        .exports
        .iter()
        .filter(|&(_, &addr)| image.in_text(addr))
        .map(|(name, &addr)| (name.clone(), addr))
        .collect();
    if let Some((name, _)) = places.iter().find(|&(_, &addr)| !image.is_function(addr)) {
        bail!("{name} is not the start of a function");
    }
    for (name, spec) in patches {
        if let Some(&addr) = places.get(name) {
            let found = fps[&addr];
            if !spec.hashes.contains(&found) {
                bail!("{name} changed: found {found:016x}; review the patch");
            }
            continue;
        }
        let matches: Vec<u64> =
            fps.iter().filter(|(_, hash)| spec.hashes.contains(hash)).map(|(&a, _)| a).collect();
        match matches.as_slice() {
            [] => bail!("{name} was not found; review the patch"),
            [addr] => {
                places.insert(name.clone(), *addr);
            }
            _ => bail!("{name} matches {} functions", matches.len()),
        }
    }
    Ok(places)
}
