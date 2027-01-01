//! Calls between translated files. They use the registers of arm64, so the types of the functions do
//! not have to be known.
use crate::addresses::external_symbol;
use crate::func::ModuleCtx;
use crate::pointer_calls::emit_shared_import;
use ir::IrBuilder;
use macho::{Image, MANGLED_PREFIX};
use patch::{Entry, native_symbol, shared_symbol, translated_symbol};
use std::collections::{BTreeMap, BTreeSet};

pub fn emit_imports(ir: &mut IrBuilder, stubs: &BTreeMap<u64, String>, ctx: &ModuleCtx<'_>) {
    let names: BTreeSet<&String> = stubs.values().collect();
    for name in names {
        let is_optional = ctx.addresses.image.optional_imports.contains(name);
        emit_shared_import(ir, name, is_optional, ctx.convention);
    }
}

/// Returns the names of the new functions.
pub fn emit_exports(
    ir: &mut IrBuilder,
    image: &Image,
    entries: &[Entry],
    ctx: &ModuleCtx<'_>,
) -> Vec<String> {
    let mut out = Vec::new();
    for (name, start) in &image.exports {
        // Only other Swift code calls these, and it knows their registers.
        let is_async = ctx.plan.funcs.get(start).is_some_and(|plan| plan.async_abi.is_some());
        let is_swift = name.starts_with(MANGLED_PREFIX) || is_async;
        if !image.is_function(*start) || image.is_main(name) || is_swift {
            continue;
        }
        let function = match (ctx.native_layouts.get(start), ctx.addresses.entry_index(*start)) {
            (Some((name, _)), _) => native_symbol(name),
            (None, Some(index)) => entries[index].cpu_symbol.clone(),
            (None, None) => translated_symbol(name),
        };
        let symbol = shared_symbol(name);
        ir.raw_line(&format!(
            "define void {}(ptr %cpu) #0 {{\n  call void @{function}(ptr %cpu)\n  ret void\n}}\n",
            external_symbol(&symbol)
        ));
        out.push(symbol);
    }
    out
}
