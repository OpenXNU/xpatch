use crate::arm64_layout::{self, Arm64Layout, Place, Ret};
use crate::ast::read_ast;
use crate::compiler::{ARM64_TARGET, Compiler, X86_64_TARGET, run, write};
use crate::declaration::{Declaration, VA_LIST_POINTER, read_declarations};
use crate::function_types::{FunctionTypes, TYPE_PREFIX, type_name};
use crate::messages::{send_name, send_symbol};
use crate::records::Records;
use crate::system::has_fetched_declarations;
use crate::type_info::{compare_types, probe_source, probe_types, write_arm64_structs};
use crate::variadic::{DirectRegs, OptionalArgs, Variadic, find_variadic, read_optional_args};
use crate::{PatchError, PatchKind, PatchSpec, spec};
use core::fmt::Write as _;
use macho::Send;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const HEADER_NAME: &str = "signatures.h";
const PROBE_NAME: &str = "probe.c";

/// `std::__1` in the name of a function.
const LIBCXX_NAMESPACE: &str = "NSt3__1";

#[derive(Debug, Clone)]
pub struct NativeAbi {
    pub declaration: Declaration,
    pub layout: Arm64Layout,
    pub types: TypeKinds,
    pub arm64_structs: String,
    pub variadic: Option<Result<Variadic, String>>,
    pub optional_args: Option<OptionalArgs>,
    /// Number of elements behind pointers, as C code that uses the parameters `a0`, `a1` and
    /// so on.
    pub arrays: BTreeMap<usize, String>,
    pub send: Option<&'static str>,
}

impl NativeAbi {
    fn link(&mut self, name: &str, types: &FunctionTypes, found: &BTreeMap<usize, Self>) {
        let kinds = std::iter::once(&mut self.types.ret).chain(&mut self.types.params);
        for (position, kind) in kinds.enumerate() {
            let index = types.uses.get(&(name.to_string(), position));
            if let Some(&index) = index.filter(|index| found.contains_key(index)) {
                *kind = TypeKind::Function(index);
            }
        }
    }

    /// Whether code that calls the function can pass all arguments.
    #[must_use]
    pub fn has_known_args(&self) -> bool {
        let has_optional =
            self.declaration.variadic || self.types.params.contains(&TypeKind::VaList);
        !has_optional || self.optional_args.is_some()
    }

    #[must_use]
    pub fn is_simple(&self) -> bool {
        let is_simple =
            |place: Place| matches!(place, Place::Gp { count: 1, .. } | Place::Fp { count: 1, .. });
        let ret = match self.layout.ret {
            Ret::Void => true,
            Ret::Memory => false,
            Ret::Regs { place, .. } => is_simple(place),
        };
        ret && !self.declaration.variadic
            && self.layout.params.iter().all(|param| is_simple(param.place) && !param.by_ref)
            && self.types.ret == TypeKind::Same
            && self.types.params.iter().all(|&kind| kind == TypeKind::Same)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeKind {
    Same,
    LongDouble(&'static str),
    Struct,
    VaList,
    Array { element: ArrayElement, is_const: bool },
    Function(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayElement {
    LongDouble(&'static str),
    Struct,
}

impl ArrayElement {
    #[must_use]
    pub const fn kind(self) -> TypeKind {
        match self {
            Self::LongDouble(ty) => TypeKind::LongDouble(ty),
            Self::Struct => TypeKind::Struct,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TypeKinds {
    pub ret: TypeKind,
    pub params: Vec<TypeKind>,
}

type Declarations = BTreeMap<String, Declaration>;
type Variadics = BTreeMap<String, Result<Variadic, String>>;

#[derive(Debug, Clone)]
pub struct ResolvedAbis {
    pub header: Option<PathBuf>,
    pub funcs: BTreeMap<String, NativeAbi>,
    /// Types of functions that are called through pointers. There is no entry for the ones that
    /// need no conversion.
    pub function_types: BTreeMap<usize, NativeAbi>,
    pub unknown_types: Vec<String>,
}

pub fn find_header(
    compiler: &Compiler,
    header: Option<&Path>,
) -> Result<Option<PathBuf>, PatchError> {
    let default_header = compiler.patch_dir.join(HEADER_NAME);
    let header = match header {
        Some(path) => Some(path),
        None => default_header.exists().then_some(default_header.as_path()),
    };
    header
        .map(|p| std::path::absolute(p).map_err(|e| PatchError::new(p, e.to_string())))
        .transpose()
}

/// Functions whose declarations are used.
pub struct Names<'a> {
    pub needed: &'a BTreeSet<String>,
    /// Those that work without one if only translated code calls them.
    pub optional: &'a BTreeSet<String>,
    pub unexported: &'a BTreeSet<String>,
}

pub fn resolve_abis(
    compiler: &Compiler,
    header: Option<&Path>,
    patches: &BTreeMap<String, PatchSpec>,
    names: &Names<'_>,
    messages: &BTreeSet<&String>,
) -> Result<ResolvedAbis, PatchError> {
    let (mut declarations, mut variadic, records) =
        collect_declarations(compiler, header, patches, names)?;
    let types = FunctionTypes::find(compiler, header, &declarations)?;
    for (i, declaration) in types.declarations.iter().enumerate() {
        let name = type_name(i);
        if declaration.variadic {
            variadic.insert(name.clone(), find_variadic(&name, declaration, None));
        }
        declarations.insert(name, declaration.clone());
    }
    let mut funcs = read_abis(compiler, header, declarations, variadic, &records)?;
    let (function_types, unknown_types) = link_function_types(&mut funcs, &types);
    if !messages.is_empty() {
        add_sends(compiler, &mut funcs, messages)?;
    }
    let header = header.map(Path::to_path_buf);
    Ok(ResolvedAbis { header, funcs, function_types, unknown_types })
}

fn add_sends(
    compiler: &Compiler,
    funcs: &mut BTreeMap<String, NativeAbi>,
    messages: &BTreeSet<&String>,
) -> Result<(), PatchError> {
    // This is still the file from `read_abis`.
    let mut cmd = compiler.clang(X86_64_TARGET);
    cmd.args(["-S", "-emit-llvm", "-o", "-"]).arg(compiler.tmp.join(PROBE_NAME));
    let ir = String::from_utf8_lossy(&run(&mut cmd)?).into_owned();
    for &name in messages {
        let Some(mut abi) = funcs.get(name).cloned() else {
            continue;
        };
        for send in Send::ALL {
            let function = send_name(send, name);
            abi.send = Some(send_symbol(&ir, send, name));
            let arm64_structs = abi.arm64_structs.replace(name, &function);
            funcs.insert(function, NativeAbi { arm64_structs, ..abi.clone() });
        }
    }
    Ok(())
}

fn read_abis(
    compiler: &Compiler,
    header: Option<&Path>,
    declarations: Declarations,
    mut variadic: Variadics,
    records: &Records,
) -> Result<BTreeMap<String, NativeAbi>, PatchError> {
    let probe = compiler.tmp.join(PROBE_NAME);
    write(&probe, &probe_source(header, &declarations))?;
    let arm64_types = probe_types(compiler, &probe, ARM64_TARGET, &declarations)?;
    let x86_64_types = probe_types(compiler, &probe, X86_64_TARGET, &declarations)?;
    let mut cmd = compiler.clang(ARM64_TARGET);
    cmd.args(["-S", "-emit-llvm", "-o", "-"]).arg(&probe);
    // Names with a `$` are quoted.
    let ir = String::from_utf8_lossy(&run(&mut cmd)?).replace('"', "");

    let mut funcs = BTreeMap::new();
    for (name, declaration) in declarations {
        let error = |reason: String| {
            let shown = if name.starts_with(TYPE_PREFIX) { &declaration.ty } else { &name };
            PatchError::new(header.unwrap_or(&compiler.patch_dir), format!("{shown}: {reason}"))
        };
        let arm64 = &arm64_types[&name];
        let types =
            compare_types(&declaration, arm64, &x86_64_types[&name], records).map_err(error)?;
        let arm64_structs =
            write_arm64_structs(&name, &declaration, &types, arm64, records).map_err(error)?;
        let param_bytes: Vec<u64> = arm64[1..].iter().map(|ty| ty.bytes).collect();
        let layout = arm64_layout::read_layout(&ir, &name, &param_bytes, declaration.variadic)
            .map_err(error)?;
        let arrays = declaration.array_counts().map_err(error)?;
        let optional_args = read_optional_args(&name, &declaration);
        let mut abi = NativeAbi {
            variadic: variadic.remove(&name),
            declaration,
            layout,
            types,
            arm64_structs,
            optional_args,
            arrays,
            send: None,
        };
        if matches!(abi.variadic, Some(Ok(Variadic::Direct(_)))) {
            abi.variadic = Some(DirectRegs::find(&abi).map(Variadic::Direct));
        }
        funcs.insert(name, abi);
    }
    Ok(funcs)
}

fn link_function_types(
    funcs: &mut BTreeMap<String, NativeAbi>,
    types: &FunctionTypes,
) -> (BTreeMap<usize, NativeAbi>, Vec<String>) {
    let mut found = BTreeMap::new();
    let mut unknown = Vec::new();
    for index in 0..types.declarations.len() {
        let name = type_name(index);
        let Some(mut abi) = funcs.remove(&name) else {
            continue;
        };
        abi.link(&name, types, &found);
        if matches!(abi.variadic, Some(Err(_))) {
            unknown.push(abi.declaration.ty);
        } else if !abi.is_simple() {
            found.insert(index, abi);
        }
    }
    for (name, abi) in funcs {
        abi.link(name, types, &found);
    }
    (found, unknown)
}

fn collect_declarations(
    compiler: &Compiler,
    header: Option<&Path>,
    patches: &BTreeMap<String, PatchSpec>,
    &Names { needed, optional, unexported }: &Names<'_>,
) -> Result<(Declarations, Variadics, Records), PatchError> {
    let mut found = BTreeMap::new();
    let mut records = Records::default();
    if let Some(header) = header {
        let nodes = read_ast(compiler, header)?;
        records.add(&nodes);
        found.extend(read_declarations(&nodes, true));
    }
    for (name, patch) in patches {
        if patch.kind == PatchKind::C && !found.contains_key(name) {
            let nodes = read_ast(compiler, &patch.path)?;
            records.add(&nodes);
            found.extend(read_declarations(&nodes, false).filter(|(n, _)| n == name));
        }
    }
    let place = &compiler.patch_dir;
    let missing = needed.iter().filter(|&name| !found.contains_key(name));
    let missing: Vec<&str> =
        missing.filter(|&name| !optional.contains(name)).map(String::as_str).collect();
    if !missing.is_empty() {
        let names = missing.join(", ");
        let hint = if missing.iter().any(|name| name.contains(LIBCXX_NAMESPACE)) {
            " (or use --libcxx, which provides the functions of libc++)"
        } else if has_fetched_declarations() {
            ""
        } else {
            " (or run `xpatch fetch-declarations` first, which knows the frameworks)"
        };
        let reason = format!("missing signatures, declare these in {HEADER_NAME}{hint}: {names}");
        return Err(PatchError::new(place, reason));
    }
    let gone = |name: &&String| spec::is_function_name(name) && !unexported.contains(*name);
    if let Some(name) = found.keys().find(gone) {
        let reason = format!("{name} was not found; review the declaration");
        return Err(PatchError::new(place, reason));
    }
    let mut variadic = BTreeMap::new();
    for name in needed {
        if let Some(declaration) = found.get(name).filter(|declaration| declaration.variadic) {
            // A patch cannot use the function for a `va_list`, which may not be patched.
            let others = (!patches.contains_key(name)).then_some(&found);
            variadic.insert(name.clone(), find_variadic(name, declaration, others));
        }
    }
    found.retain(|name, _| needed.contains(name) || unexported.contains(name));
    Ok((found, variadic, records))
}

pub(crate) fn write_includes(out: &mut String, header: Option<&Path>) {
    for name in ["stdarg.h", "stdatomic.h", "stdbool.h", "stddef.h", "stdint.h"] {
        let _ = writeln!(out, "#include <{name}>");
    }
    let _ = writeln!(out, "typedef __typeof__(&((va_list *)0)[0][0]) {VA_LIST_POINTER};");
    if let Some(header) = header {
        let _ = writeln!(out, "#include \"{}\"", header.display());
    }
}
