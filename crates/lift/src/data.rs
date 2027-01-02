use crate::addresses::{Addresses, HEADER, external_symbol, offset};
use crate::exceptions::{emit_type_infos, used_symbols};
use crate::func::segment_symbol;
use crate::set_jump::is_set_jump;
use core::fmt::Write as _;
use core::ops::Range;
use ir::{DECLARED_FUNCTIONS, IrBuilder, LiftError};
use macho::{Fixup, Image, Reference, Segment, SharedType, TYPE_NAME_NOT_UNIQUE, ThreadVar};
use patch::{ENTRY_TABLE, TEXT_SYMBOL, lazy_flag_symbol, lazy_pointers_symbol};
use std::collections::{BTreeMap, BTreeSet};

const POINTER_BYTES: usize = 8;
const RELATIVE_BYTES: usize = 4;
/// Section for a segment with Objective-C or Swift data. xpatch splits it after linking.
pub const IMAGE_SECTION: &str = "__xpatch_image";
const PAGE_BYTES: u64 = 4096;
const ZERO_BLOCK: usize = 256;

enum Value {
    Pointer(String),
    Relative(String),
}

impl Value {
    const fn bytes(&self) -> usize {
        match self {
            Self::Pointer(_) => POINTER_BYTES,
            Self::Relative(_) => RELATIVE_BYTES,
        }
    }
}

type Values = BTreeMap<u64, Value>;

pub fn pointed_functions(image: &Image) -> impl Iterator<Item = u64> {
    let targets = image.fixups.iter().filter_map(|fixup| match fixup {
        Fixup::Rebase { target, .. } => Some(*target),
        Fixup::Bind { symbol, .. } => image.exports.get(symbol).copied(),
    });
    let methods = image.objc.methods.iter().filter_map(|method| method.function);
    let swift = image.swift.references.values().map(|reference| reference.target);
    let others = image.initializers.iter().copied().chain(methods).chain(swift);
    targets.chain(others).filter(|&addr| image.is_function(addr))
}

pub fn emit_data(
    ir: &mut IrBuilder,
    image: &Image,
    addresses: &Addresses<'_>,
    function_pointers: &BTreeSet<u64>,
    called: &BTreeSet<&str>,
) -> Result<(), LiftError> {
    let values = find_values(image, addresses)?;
    emit_externals(ir, image, function_pointers, called);
    let mut used = Vec::new();
    for segment in &image.segments {
        let name = segment_symbol(&segment.name);
        if image.runtime_sections(&segment.name).next().is_some() {
            let section = format!("section \"{},{IMAGE_SECTION}\", ", segment.name);
            emit_segment(ir, segment, &section, &values)?;
            used.push(format!("ptr @{name}"));
        } else {
            emit_segment(ir, segment, "", &values)?;
        }
    }
    if !used.is_empty() {
        ir.raw_line(&format!(
            "@llvm.used = appending global [{} x ptr] [{}], section \"llvm.metadata\"",
            used.len(),
            used.join(", ")
        ));
    }
    emit_thread_vars(ir, image, addresses, &values)?;
    for (name, &addr) in &image.exports {
        if !image.in_text(addr) && !image.thread_vars.is_descriptor(addr) {
            let value = addresses.data(addr)?;
            ir.raw_line(&format!("{} = alias i8, ptr {value}", external_symbol(name)));
        }
    }
    emit_shared_types(ir, image, &values)?;
    emit_type_infos(ir, addresses, image.exceptions.values())?;
    let text = addresses.data(image.text_addr)?;
    ir.raw_line(&format!("@{TEXT_SYMBOL} = hidden alias i8, ptr {text}"));
    for (i, library) in image.lazy_libraries.iter().enumerate() {
        let (flag, pointers) = (addresses.data(library.flag)?, addresses.data(library.pointers)?);
        ir.raw_line(&format!("@{} = hidden alias i8, ptr {flag}", lazy_flag_symbol(i)));
        ir.raw_line(&format!("@{} = hidden alias i8, ptr {pointers}", lazy_pointers_symbol(i)));
    }
    ir.raw_line(&format!("@{ENTRY_TABLE} = external hidden constant [0 x i8]\n"));
    Ok(())
}

fn find_values(image: &Image, addresses: &Addresses<'_>) -> Result<Values, LiftError> {
    let mut values = Values::new();
    let used = image.fixups.iter().filter(|fixup| !image.thread_vars.is_descriptor(fixup.vmaddr()));
    for fixup in used {
        let (vmaddr, value) = match fixup {
            Fixup::Rebase { vmaddr, target } => {
                (*vmaddr, addresses.pointer(target & !TYPE_NAME_NOT_UNIQUE)?)
            }
            Fixup::Bind { vmaddr, symbol, addend, .. } => {
                (*vmaddr, offset(&addresses.symbol(symbol)?, addend.cast_unsigned()))
            }
        };
        values.insert(vmaddr, Value::Pointer(value));
    }
    // The arm64 code still loads from descriptors, although nothing uses the result.
    for &slot in image.thread_vars.pointers.keys() {
        values.insert(slot, Value::Pointer(addresses.data(slot)?));
    }
    let objc = image.objc.relative_pointers.iter();
    let objc = objc.map(|(&vmaddr, &target)| (vmaddr, Reference { target, tag: 0 }));
    let swift = image.swift.references.iter().map(|(&vmaddr, &reference)| (vmaddr, reference));
    for (vmaddr, Reference { target, tag }) in objc.chain(swift) {
        let to = offset(&addresses.pointer(target)?, tag.into());
        let from = addresses.data(vmaddr)?;
        let distance =
            format!("i64 sub (i64 ptrtoint (ptr {to} to i64), i64 ptrtoint (ptr {from} to i64))");
        values.insert(vmaddr, Value::Relative(format!("trunc ({distance} to i32)")));
    }
    Ok(values)
}

fn emit_externals(
    ir: &mut IrBuilder,
    image: &Image,
    function_pointers: &BTreeSet<u64>,
    called: &BTreeSet<&str>,
) {
    let retains = image.retain_stubs();
    let retains: BTreeSet<&str> = retains.values().map(|retain| retain.function).collect();
    let personalities = image.exceptions.values().map(|table| &table.personality);
    let personalities: BTreeSet<&String> = personalities.collect();
    let is_personality = |name: &str| personalities.iter().any(|&other| other == name);
    let functions = image.stubs.values().chain(personalities.iter().copied()).map(String::as_str);
    let functions: BTreeSet<&str> = functions.collect();
    let bound = image.fixups.iter().filter_map(|fixup| match fixup {
        Fixup::Bind { vmaddr, symbol, .. } if !image.thread_vars.is_descriptor(*vmaddr) => {
            Some(symbol)
        }
        _ => None,
    });
    let pointers = function_pointers.iter().filter_map(|addr| image.stubs.get(addr));
    let names = bound.chain(pointers).map(String::as_str);
    let names = names.chain(called.iter().copied());
    let names: BTreeSet<&str> = names.chain(used_symbols(image.exceptions.values())).collect();
    let types = image.shared_types.values().map(|ty| &ty.symbol);
    let own: BTreeSet<&str> = image.exports.keys().chain(types).map(String::as_str).collect();
    for name in names {
        let symbol = external_symbol(name);
        let is_own = own.contains(name) && !is_personality(name) && !retains.contains(name);
        if is_own || DECLARED_FUNCTIONS.contains(&name) || is_set_jump(name) {
            continue;
        }
        let linkage =
            if image.optional_imports.contains(name) { "extern_weak" } else { "external" };
        if functions.contains(name) || called.contains(name) {
            ir.raw_line(&format!("declare {linkage} void {symbol}()"));
        } else {
            ir.raw_line(&format!("{symbol} = {linkage} global i8"));
        }
    }
    ir.raw_line(&format!("{HEADER} = external hidden global i8"));
}

fn emit_segment(
    ir: &mut IrBuilder,
    segment: &Segment,
    section: &str,
    values: &Values,
) -> Result<(), LiftError> {
    let range = segment.vmaddr..segment.vmaddr + segment.content.len() as u64;
    let has_pointers =
        values.range(range.clone()).any(|(_, value)| matches!(value, Value::Pointer(_)));
    let kind = if segment.writable || has_pointers { "global" } else { "constant" };
    let value = initial_value(segment, range, values)?;
    ir.raw_line(&format!(
        "@{} = internal {kind} {value}, {section}align {PAGE_BYTES}",
        segment_symbol(&segment.name)
    ));
    Ok(())
}

/// These are copies, because Mach-O has no weak symbols inside of other data.
fn emit_shared_types(ir: &mut IrBuilder, image: &Image, values: &Values) -> Result<(), LiftError> {
    let mut seen = BTreeSet::new();
    let types = image.shared_types.iter().filter(|(_, ty)| seen.insert(&ty.symbol));
    for (&addr, SharedType { symbol, bytes }) in types {
        let segment = image
            .segment_at(addr)
            .ok_or_else(|| LiftError::new(addr, "type outside the image segments"))?;
        let value = initial_value(segment, addr..addr + bytes, values)?;
        let symbol = external_symbol(symbol);
        ir.raw_line(&format!("{symbol} = weak global {value}, align {POINTER_BYTES}"));
    }
    Ok(())
}

fn emit_thread_vars(
    ir: &mut IrBuilder,
    image: &Image,
    addresses: &Addresses<'_>,
    values: &Values,
) -> Result<(), LiftError> {
    let mut declared = BTreeSet::new();
    for (&key, var) in &image.thread_vars.vars {
        let symbol = addresses.thread_var(key);
        match var {
            ThreadVar::Imported { .. } => {
                if declared.insert(symbol.clone()) {
                    ir.raw_line(&format!("{symbol} = external thread_local global i8"));
                }
            }
            ThreadVar::Local { value, align } => {
                let names = image.exports.values().filter(|&&addr| addr == key).count();
                if names > 1 {
                    return Err(LiftError::new(key, "thread-local variable with several names"));
                }
                let linkage = if names == 0 { "internal " } else { "" };
                let segment = image
                    .segment_at(value.start)
                    .ok_or_else(|| LiftError::new(key, "thread-local variable without a value"))?;
                let value = initial_value(segment, value.clone(), values)?;
                ir.raw_line(&format!(
                    "{symbol} = {linkage}thread_local global {value}, align {align}"
                ));
            }
        }
    }
    Ok(())
}

fn initial_value(
    segment: &Segment,
    range: Range<u64>,
    values: &Values,
) -> Result<String, LiftError> {
    let position = |addr: u64| usize::try_from(addr - segment.vmaddr).unwrap_or(usize::MAX);
    let end = position(range.end).min(segment.content.len());
    let mut done = position(range.start).min(end);
    let mut parts = Vec::new();
    for (&vmaddr, value) in values.range(range) {
        let start = position(vmaddr);
        if start < done || start + value.bytes() > end {
            return Err(LiftError::new(vmaddr, "overlapping pointers"));
        }
        parts.push((done..start, Some(value)));
        done = start + value.bytes();
    }
    parts.push((done..end, None));
    let mut fields = Vec::new();
    for (range, value) in parts {
        push_bytes(&mut fields, &segment.content[range]);
        match value {
            Some(Value::Pointer(value)) => fields.push(("ptr".to_string(), value.clone())),
            Some(Value::Relative(value)) => fields.push(("i32".to_string(), value.clone())),
            None => {}
        }
    }
    let types: Vec<&str> = fields.iter().map(|(ty, _)| ty.as_str()).collect();
    let values: Vec<String> = fields.iter().map(|(ty, value)| format!("{ty} {value}")).collect();
    Ok(format!("<{{ {} }}> <{{ {} }}>", types.join(", "), values.join(", ")))
}

/// Large variables without a value would otherwise make up most of the IR.
fn push_bytes(fields: &mut Vec<(String, String)>, bytes: &[u8]) {
    let is_zero = |block: &[u8]| block.len() == ZERO_BLOCK && block.iter().all(|&byte| byte == 0);
    let mut rest = bytes;
    while !rest.is_empty() {
        let has_value = !is_zero(&rest[..rest.len().min(ZERO_BLOCK)]);
        let blocks = rest.chunks(ZERO_BLOCK).take_while(|block| is_zero(block) != has_value);
        let (run, after) = rest.split_at(blocks.map(<[u8]>::len).sum());
        let value = if has_value {
            format!("c\"{}\"", encode_bytes(run))
        } else {
            "zeroinitializer".to_string()
        };
        fields.push((format!("[{} x i8]", run.len()), value));
        rest = after;
    }
}

fn encode_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 3);
    for byte in bytes {
        if byte.is_ascii_alphanumeric() {
            out.push(char::from(*byte));
        } else {
            let _ = write!(out, "\\{byte:02X}");
        }
    }
    out
}
