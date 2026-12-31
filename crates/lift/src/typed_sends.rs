use crate::addresses::Addresses;
use ir::{IrBuilder, LiftError};
use macho::{Image, Send};
use patch::{ResolvedAbis, TYPED_SENDS_TABLE, native_symbol};

const ROW: &str = "{ ptr, ptr, ptr, ptr }";

/// Writes a table with the methods that need a conversion of their arguments or results, and
/// returns the number of its rows. The rows of a selector are next to each other.
pub fn emit(
    ir: &mut IrBuilder,
    image: &Image,
    addresses: &Addresses<'_>,
    abis: &ResolvedAbis,
) -> Result<usize, LiftError> {
    let mut rows = Vec::new();
    let mut add = |pointer, to_object: u64, to_super: u64, types: &str| {
        let (to_object, to_super) = (&image.stubs[&to_object], &image.stubs[&to_super]);
        if !abis.funcs[to_object].is_simple() {
            rows.push(format!(
                "{ROW} {{ ptr {}, ptr @{}, ptr @{}, ptr {types} }}",
                addresses.data(pointer)?,
                native_symbol(to_object),
                native_symbol(to_super)
            ));
        }
        Ok::<_, LiftError>(())
    };
    let mut strings = Vec::new();
    for (&pointer, selector) in &image.objc.selectors {
        let stub = |send| image.objc.typed_sends.get(&(send, selector.clone()));
        if let (Some(&to_object), Some(&to_super)) = (stub(Send::ToObject), stub(Send::ToSuper)) {
            add(pointer, to_object, to_super, "null")?;
        }
        for variant in image.objc.send_variants.iter().filter(|v| v.selector == *selector) {
            let name = format!("@{TYPED_SENDS_TABLE}.{}", strings.len());
            add(pointer, variant.to_object, variant.to_super, &name)?;
            let bytes = variant.types.len() + 1;
            let types = variant.types.replace('"', "\\22");
            strings.push(format!("{name} = private constant [{bytes} x i8] c\"{types}\\00\""));
        }
    }
    for string in &strings {
        ir.raw_line(string);
    }
    if !rows.is_empty() {
        ir.raw_line(&format!(
            "@{TYPED_SENDS_TABLE} = hidden constant [{} x {ROW}] [{}]",
            rows.len(),
            rows.join(", ")
        ));
    }
    Ok(rows.len())
}
