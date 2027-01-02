use crate::addresses::{Addresses, external_symbol};
use abi::DecodedFn;
use arm64::Reg;
use ir::ops::Icmp;
use ir::{IrBuilder, IrType, Label, LiftError};
use macho::{CallSite, ExceptionTable, Handler, TypeInfo};
use std::collections::BTreeSet;
use std::slice;

const EXCEPTION: Reg = Reg::from_bits(0);
const SELECTOR: Reg = Reg::from_bits(1);

fn handled_types(table: &ExceptionTable) -> impl Iterator<Item = &TypeInfo> {
    let handlers = table.call_sites.iter().flat_map(|site| &site.handlers);
    handlers.flat_map(|handler| match handler {
        Handler::Catch { type_info, .. } => slice::from_ref(type_info),
        Handler::AllExcept(types) => types,
    })
}

/// The personality functions, and types from other libraries.
pub fn used_symbols<'a>(
    tables: impl Iterator<Item = &'a ExceptionTable>,
) -> impl Iterator<Item = &'a str> {
    tables.flat_map(|table| {
        let types = handled_types(table).filter_map(|type_info| match type_info {
            TypeInfo::Imported(name) => Some(name),
            _ => None,
        });
        types.chain([&table.personality]).map(String::as_str)
    })
}

pub fn emit_type_infos<'a>(
    ir: &mut IrBuilder,
    addresses: &Addresses<'_>,
    tables: impl Iterator<Item = &'a ExceptionTable>,
) -> Result<(), LiftError> {
    let local: BTreeSet<u64> = tables
        .flat_map(handled_types)
        .filter_map(|type_info| match type_info {
            TypeInfo::Local(addr) => Some(*addr),
            _ => None,
        })
        .collect();
    for addr in local {
        let value = addresses.data(addr)?;
        ir.raw_line(&format!("@type_info_{addr:x} = internal alias i8, ptr {value}"));
    }
    Ok(())
}

pub fn unwind_label(f: &DecodedFn, addr: u64) -> Option<String> {
    f.landing_pads.get(&addr).map(|pad| pad_label(pad.site))
}

pub fn emit_landing_pads(ir: &mut IrBuilder, f: &DecodedFn, table: &ExceptionTable) {
    for (i, site) in table.call_sites.iter().enumerate() {
        let used = f.landing_pads.values().any(|pad| pad.site == i);
        if let Some(target) = site.landing_pad.filter(|_| used) {
            ir.label(pad_label(i));
            emit_landing_pad(ir, site);
            ir.br(Label(target));
        }
    }
}

fn emit_landing_pad(ir: &mut IrBuilder, site: &CallSite) {
    let mut clauses = String::new();
    if site.cleanup {
        clauses.push_str(" cleanup");
    }
    for handler in &site.handlers {
        clauses.push_str(&clause(handler));
    }
    let pad = ir.emit_val(format_args!("landingpad {{ ptr, i32 }}{clauses}"));
    let exception = ir.emit_val(format_args!("extractvalue {{ ptr, i32 }} {pad}, 0"));
    let found = ir.emit_val(format_args!("extractvalue {{ ptr, i32 }} {pad}, 1"));
    let exception = ir.ptr_to_int(exception);
    ir.store_slot(EXCEPTION, exception);

    // LLVM numbers the types in its own way, but the arm64 code compares with fixed numbers.
    // Negative numbers mean that the type is not allowed, and the code only checks the sign.
    let not_allowed = ir.icmp(Icmp::Slt, IrType::I32, found, 0);
    let mut selector = ir.select(not_allowed, IrType::I64, -1, 0);
    for handler in site.handlers.iter().rev() {
        let Handler::Catch { selector: number, type_info } = handler else {
            continue;
        };
        let symbol = type_symbol(type_info);
        let id = ir.emit_val(format_args!("call i32 @llvm.eh.typeid.for.p0(ptr {symbol})"));
        let is_type = ir.icmp(Icmp::Eq, IrType::I32, found, id);
        selector = ir.select(is_type, IrType::I64, *number, selector);
    }
    ir.store_slot(SELECTOR, selector);
}

fn clause(handler: &Handler) -> String {
    match handler {
        Handler::Catch { type_info, .. } => format!(" catch ptr {}", type_symbol(type_info)),
        Handler::AllExcept(types) if types.is_empty() => {
            " filter [0 x ptr] zeroinitializer".to_string()
        }
        Handler::AllExcept(types) => {
            let list: Vec<String> =
                types.iter().map(|ty| format!("ptr {}", type_symbol(ty))).collect();
            format!(" filter [{} x ptr] [{}]", types.len(), list.join(", "))
        }
    }
}

fn type_symbol(type_info: &TypeInfo) -> String {
    match type_info {
        TypeInfo::Any => "null".to_string(),
        TypeInfo::Local(addr) => format!("@type_info_{addr:x}"),
        TypeInfo::Imported(name) => external_symbol(name),
    }
}

fn pad_label(site: usize) -> String {
    format!("pad_{site}")
}
