use crate::addresses::{Addresses, external_symbol};
use crate::data::emit_data;
use crate::fp_environment::strict_functions;
use crate::func::{self, ModuleCtx};
use crate::plan::{ModulePlan, plan_module};
use crate::ret_shape::{RetShape, direct_symbol, emit_result_types};
use crate::undeclared::{Undeclared, find_undeclared};
use crate::{cpu, pointer_calls, set_jump, shared, swift_calls, typed_sends};
use abi::{Convention, DecodedFn, EntryAbi, NativeCallRegs, Outside, SwiftFunctions};
use arm64::RegSet;
use ir::{INTRINSIC_DECLS, IrBuilder, LiftError};
use macho::{Image, Retain, Send};
use patch::{
    Arm64Layout, CALL_POINTER, Entry, Export, LAZY_LOAD, PatchSpec, ResolvedAbis, native_symbol,
    original_symbol, translated_symbol,
};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

const TARGET_HEADER: &str = "\
target datalayout = \"e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
target triple = \"x86_64-apple-macos13.0.0\"
";

/// The text of this many functions is in the memory at the same time.
const FUNCTIONS_IN_MEMORY: usize = 1024;

pub struct LiftOutput {
    pub ir: String,
    pub export_bridges: Vec<Export>,
    pub native_bridges: Vec<String>,
    pub entries: Vec<Entry>,
    pub initializers: Vec<usize>,
    pub undeclared: Vec<Undeclared>,
    /// Async functions that could have more arguments than those that were found.
    pub unknown_args: Vec<u64>,
    pub unknown_selectors: BTreeSet<String>,
    /// Functions that were replaced with a trap, and why.
    pub trapped: Vec<String>,
    pub typed_sends: usize,
    /// Names for calls from other translated files.
    pub shared_exports: Vec<String>,
}

/// Names and addresses of the functions that code outside of the library can call.
#[derive(Clone, Copy)]
pub struct Callable<'a> {
    pub exports: &'a BTreeMap<String, u64>,
    pub unexported: &'a BTreeMap<u64, String>,
    /// Exports whose arguments and results are not known.
    pub untyped: &'a BTreeMap<String, u64>,
    /// Functions of other translated files whose types are not known, by the address of the stub.
    pub shared: &'a BTreeMap<u64, String>,
    /// The ones of them that never return.
    pub noreturn: &'a BTreeSet<u64>,
    /// Functions of macOS whose types are not known, by the address of the stub.
    pub guessed: &'a BTreeMap<u64, String>,
}

#[derive(Clone, Copy)]
pub struct CodeOptions<'a> {
    pub cpu_attributes: &'a str,
    /// Makes the build faster, and code that only uses the lower halves of vectors slower.
    pub whole_vectors: bool,
}

/// Gives each function to `store`, because together they can be larger than the memory. The output
/// has the rest of the module.
pub fn emit_module(
    image: &Image,
    decoded: &mut BTreeMap<u64, DecodedFn>,
    callable: Callable<'_>,
    patches: &BTreeMap<String, PatchSpec>,
    abis: &ResolvedAbis,
    options: CodeOptions<'_>,
    store: &mut dyn FnMut(&str) -> io::Result<()>,
) -> Result<LiftOutput, LiftError> {
    let Callable { exports: places, unexported, .. } = callable;
    let native_layouts = collect_native_layouts(image, &callable, patches, abis)?;
    let entry_abis = collect_entry_abis(places, unexported, patches, abis)?;
    let (retains, swift_stubs) = (image.retain_stubs(), image.swift_stubs());
    let native_regs = collect_native_regs(&native_layouts, abis, &retains);
    let called = called_functions(&retains, &swift_stubs);
    let untyped = join([&swift_stubs, callable.shared, callable.guessed]);
    let (convention, swift) = (find_convention(image), swift_functions(image, decoded));
    let outside = Outside {
        entries: &entry_abis,
        natives: &native_regs,
        untyped: &untyped,
        noreturn: callable.noreturn,
        convention,
        swift: &swift,
    };
    let ModulePlan { mut program, function_pointers, pointed, unknown_selectors, mut trapped } =
        plan_module(image, decoded, &outside, &callable.untyped.values().copied().collect())?;
    set_jump::keep_frames(&mut program, decoded, &native_layouts);
    let addresses = Addresses::new(image, &pointed, &program, decoded);
    let lost = addresses.lost.iter();
    trapped.extend(lost.map(|addr| format!("{addr:#x}: pointer into the middle of a function")));

    let mut ir = emit_header(options.cpu_attributes);
    let results = program.funcs.values().map(|plan| plan.live_out);
    let results = results.chain(abis.funcs.values().map(|abi| abi.layout.ret_regs));
    let results = results.chain(native_layouts.values().map(|(_, layout)| layout.ret_regs));
    let results = results.chain(swift_calls::results(&swift.results, convention));
    emit_result_types(&mut ir, results.map(RetShape::new), pointer_calls::results(convention));
    emit_data(&mut ir, image, &addresses, &function_pointers, &called)?;
    let native_bridges = emit_bridge_decls(&mut ir, &native_layouts);
    let typed_sends = typed_sends::emit(&mut ir, image, &addresses, abis)?;
    let ctx = ModuleCtx {
        exceptions: &image.exceptions,
        addresses: &addresses,
        plan: &program,
        native_layouts: &native_layouts,
        untyped: &untyped,
        shared: callable.shared,
        retains: &retains,
        convention,
        swift_results: &swift.results,
        strict_fp: strict_functions(image, decoded),
        whole_vectors: options.whole_vectors,
    };
    emit_functions(&mut ir, decoded, places, patches, &ctx, store)?;
    let mut export_bridges = emit_exports(&mut ir, places, patches, &ctx);
    let entries = emit_entries(&mut ir, &addresses, callable, &ctx);
    let shared_exports = shared::emit_exports(&mut ir, image, &entries, &ctx);
    export_bridges.extend(unexported_bridges(unexported, &pointed));
    Ok(LiftOutput {
        ir: ir.finish(),
        export_bridges,
        native_bridges,
        initializers: addresses.entry_indices(&image.initializers),
        undeclared: find_undeclared(image, &ctx, decoded, &function_pointers, &entries),
        entries,
        unknown_args: program.unknown_args.clone(),
        unknown_selectors,
        trapped,
        typed_sends,
        shared_exports,
    })
}

fn join(maps: [&BTreeMap<u64, String>; 3]) -> BTreeMap<u64, String> {
    maps.into_iter().flatten().map(|(&addr, name)| (addr, name.clone())).collect()
}

fn find_convention(image: &Image) -> Convention {
    if image.has_swift() { Convention::SWIFT } else { Convention::C }
}

fn swift_functions(image: &Image, decoded: &BTreeMap<u64, DecodedFn>) -> SwiftFunctions {
    let inputs = |start| decoded.get(&start).map_or(RegSet::EMPTY, DecodedFn::inputs);
    let args = image.swift_args(inputs);
    SwiftFunctions {
        async_functions: image.swift.async_functions.clone(),
        async_stubs: image.async_stubs(),
        stub_args: image.swift_stub_args(&args),
        results: image.swift_results(inputs),
        args,
    }
}

fn called_functions<'a>(
    retains: &'a BTreeMap<u64, Retain>,
    untyped: &'a BTreeMap<u64, String>,
) -> BTreeSet<&'a str> {
    let retains = retains.values().map(|retain| retain.function);
    retains.chain(untyped.values().map(String::as_str)).collect()
}

fn emit_header(cpu_attributes: &str) -> IrBuilder {
    let mut ir = IrBuilder::new();
    ir.raw_line(TARGET_HEADER);
    ir.raw_line(INTRINSIC_DECLS);
    ir.raw_line(&format!("declare void @{CALL_POINTER}(ptr, i64)"));
    set_jump::emit_declarations(&mut ir);
    ir.raw_line(&format!("attributes #0 = {{ uwtable \"no-builtins\" {cpu_attributes} }}"));
    ir
}

fn unexported_bridges(
    unexported: &BTreeMap<u64, String>,
    pointed: &BTreeSet<u64>,
) -> impl Iterator<Item = Export> {
    let functions = unexported.iter().filter(|(start, _)| pointed.contains(start));
    functions.map(|(&start, function)| Export {
        symbol: entry_name(start),
        function: function.clone(),
        visible: false,
    })
}

fn collect_entry_abis(
    places: &BTreeMap<String, u64>,
    unexported: &BTreeMap<u64, String>,
    patches: &BTreeMap<String, PatchSpec>,
    abis: &ResolvedAbis,
) -> Result<BTreeMap<u64, EntryAbi>, LiftError> {
    let mut out = BTreeMap::new();
    let unexported = unexported.iter().map(|(&addr, name)| (name, addr));
    for (name, addr) in places.iter().map(|(name, &addr)| (name, addr)).chain(unexported) {
        let Some(abi) = abis.funcs.get(name) else {
            return Err(LiftError::new(addr, format!("missing signature for export '{name}'")));
        };
        let is_replaced = patches.get(name).is_some_and(|patch| !patch.calls_original);
        if !is_replaced && !abi.has_known_args() {
            let reason = "variadic arguments of unknown types";
            return Err(LiftError::new(addr, format!("{name}: {reason}")));
        }
        out.insert(
            addr,
            EntryAbi {
                ret_regs: abi.layout.ret_regs,
                stack_bytes: abi.layout.stack_bytes,
                optional_args: abi.layout.variadic_offset,
            },
        );
    }
    Ok(out)
}

fn collect_native_layouts(
    image: &Image,
    callable: &Callable<'_>,
    patches: &BTreeMap<String, PatchSpec>,
    abis: &ResolvedAbis,
) -> Result<BTreeMap<u64, (String, Arm64Layout)>, LiftError> {
    let mut out = BTreeMap::new();
    let retains = image.retain_stubs();
    let patched = patches.keys().filter_map(|name| Some((callable.exports.get(name)?, name)));
    let stubs = image.stubs.iter().filter(|(addr, name)| {
        Send::from_symbol(name).is_none()
            && !image.is_swift_function(name)
            && !retains.contains_key(addr)
            && !callable.shared.contains_key(addr)
            && !callable.guessed.contains_key(addr)
    });
    for (&addr, name) in patched.chain(stubs) {
        let error = |reason: &str| LiftError::new(addr, format!("{name}: {reason}"));
        let abi = abis.funcs.get(name).ok_or_else(|| error("missing signature"))?;
        match &abi.variadic {
            Some(Err(reason)) => return Err(error(reason)),
            _ => out.insert(addr, (name.clone(), abi.layout.clone())),
        };
    }
    Ok(out)
}

fn collect_native_regs(
    layouts: &BTreeMap<u64, (String, Arm64Layout)>,
    abis: &ResolvedAbis,
    retains: &BTreeMap<u64, Retain>,
) -> BTreeMap<u64, NativeCallRegs> {
    let regs = |(name, layout): &(String, Arm64Layout)| NativeCallRegs {
        arg_regs: layout.arg_regs,
        ret_regs: layout.ret_regs,
        // It is called before the arguments of the real function are used.
        clobbered: if name == LAZY_LOAD { RegSet::EMPTY } else { Convention::C.clobbered },
        stack_bytes: layout.stack_bytes,
        noreturn: abis.funcs[name].declaration.noreturn,
    };
    let typed = layouts.iter().map(|(&addr, native)| (addr, regs(native)));
    typed.chain(retains.iter().map(|(&addr, retain)| (addr, retain_regs(retain)))).collect()
}

fn retain_regs(retain: &Retain) -> NativeCallRegs {
    let result = if retain.returns_object { RegSet::gp(0..=0) } else { RegSet::EMPTY };
    let register = retain.register.unwrap_or_default();
    NativeCallRegs {
        arg_regs: RegSet::gp(register..=register),
        ret_regs: result,
        clobbered: if retain.keeps_registers { result } else { Convention::C.clobbered },
        stack_bytes: 0,
        noreturn: false,
    }
}

fn emit_functions(
    ir: &mut IrBuilder,
    decoded: &BTreeMap<u64, DecodedFn>,
    places: &BTreeMap<String, u64>,
    patches: &BTreeMap<String, PatchSpec>,
    ctx: &ModuleCtx<'_>,
    store: &mut dyn FnMut(&str) -> io::Result<()>,
) -> Result<(), LiftError> {
    let rest = ir.take();
    let replaced: BTreeMap<u64, bool> =
        patches.iter().filter_map(|(n, p)| places.get(n).map(|&a| (a, p.calls_original))).collect();
    let functions: Vec<_> =
        decoded.iter().filter(|(start, _)| replaced.get(start) != Some(&false)).collect();
    let emit = |&(&start, f): &(&u64, &DecodedFn)| {
        let mut ir = IrBuilder::new();
        ir.whole_vectors = ctx.whole_vectors;
        func::emit_direct_fn(&mut ir, f, &ctx.plan.funcs[&start], ctx)?;
        Ok((start, ir.finish()))
    };
    for functions in functions.chunks(FUNCTIONS_IN_MEMORY) {
        let texts: Vec<_> = functions.par_iter().map(emit).collect::<Result<_, LiftError>>()?;
        for (start, text) in texts {
            store(&text).map_err(|error| LiftError::new(start, error.to_string()))?;
        }
    }
    ir.raw_line(&rest);
    Ok(())
}

fn emit_exports(
    ir: &mut IrBuilder,
    places: &BTreeMap<String, u64>,
    patches: &BTreeMap<String, PatchSpec>,
    ctx: &ModuleCtx<'_>,
) -> Vec<Export> {
    let mut export_bridges = Vec::new();
    for (name, &start) in places {
        let fplan = &ctx.plan.funcs[&start];
        match patches.get(name) {
            Some(p) if !p.calls_original => {}
            Some(_) => {
                let sym = original_symbol(name);
                cpu::emit_cpu_entry(ir, start, &translated_symbol(&sym), fplan);
                export_bridges.push(Export { symbol: sym, function: name.clone(), visible: true });
            }
            None => {
                cpu::emit_cpu_entry(ir, start, &translated_symbol(name), fplan);
                export_bridges.push(Export {
                    symbol: name.clone(),
                    function: name.clone(),
                    visible: true,
                });
            }
        }
    }
    export_bridges
}

fn emit_entries(
    ir: &mut IrBuilder,
    addresses: &Addresses<'_>,
    callable: Callable<'_>,
    ctx: &ModuleCtx<'_>,
) -> Vec<Entry> {
    let names: BTreeMap<u64, &String> =
        callable.exports.iter().map(|(name, &addr)| (addr, name)).collect();
    let mut untyped: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    for (name, &addr) in callable.untyped {
        if ctx.plan.funcs[&addr].async_abi.is_some() {
            let function = direct_symbol(addr);
            ir.raw_line(&format!("{} = alias void (), ptr @{function}", external_symbol(name)));
            continue;
        }
        untyped.entry(addr).or_default().push(name.clone());
    }
    pointer_calls::emit_dispatcher(ir, &addresses.functions, ctx.convention);
    shared::emit_imports(ir, callable.shared, ctx);
    let mut entries = Vec::new();
    for &start in &addresses.functions {
        let cpu_symbol = match ctx.native_layouts.get(&start) {
            Some((name, _)) => {
                let native = native_symbol(name);
                pointer_calls::emit_native_entry(ir, start, &native, ctx.convention);
                native
            }
            None => {
                let symbol = translated_symbol(&entry_name(start));
                let plan = &ctx.plan.funcs[&start];
                cpu::emit_cpu_entry(ir, start, &symbol, plan);
                pointer_calls::emit_entry(ir, start, plan, ctx.convention);
                symbol
            }
        };
        let c_symbol = match names.get(&start) {
            Some(name) => Some(name.to_string()),
            None => callable.unexported.contains_key(&start).then(|| entry_name(start)),
        };
        let exports = untyped.remove(&start).unwrap_or_default();
        entries.push(Entry { cpu_symbol, c_symbol, exports });
    }
    entries
}

fn entry_name(start: u64) -> String {
    format!("at_{start:x}")
}

fn emit_bridge_decls(
    ir: &mut IrBuilder,
    native_layouts: &BTreeMap<u64, (String, Arm64Layout)>,
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (sym, layout) in native_layouts.values() {
        if seen.insert(sym.as_str()) {
            cpu::emit_native_bridge(ir, sym, layout);
            out.push(sym.clone());
        }
    }
    ir.raw_line("");
    out
}
