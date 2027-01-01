//! The registers with the results of a function, from the types in its name.
use super::layout::Layout;
use super::types::{Kind, Type};
use super::{CLOSURE, GETTER, MANGLED_PREFIX, Node, Parser, SUBSCRIPT_GETTER, WITNESS_SUFFIX};
use crate::swift::own_types::OwnTypes;
use arm64::RegSet;
use std::ops::RangeInclusive;

const SETTER: &str = "vs";
const DEALLOCATOR: &str = "CfD";
const ERROR: RegSet = RegSet::gp(21..=21);

/// Returns `None` if the name does not tell the results. Functions, initializers, accessors and
/// closures are supported.
pub(in crate::swift) fn results(name: &str, types: &OwnTypes<'_>) -> Option<RegSet> {
    let text = name.strip_prefix(MANGLED_PREFIX)?;
    let suffixes = [WITNESS_SUFFIX, "Tj", "Tq", "Z"];
    let text = suffixes.iter().fold(text, |text, suffix| text.strip_suffix(suffix).unwrap_or(text));
    if text.ends_with(SETTER) || text.ends_with(DEALLOCATOR) {
        return Some(RegSet::EMPTY);
    }
    let getter = text.strip_suffix(GETTER);
    let text = getter
        .or_else(|| text.strip_suffix('F'))
        .or_else(|| text.strip_suffix(SUBSCRIPT_GETTER))
        .or_else(|| text.strip_suffix("cfC").or_else(|| text.strip_suffix("cfc")))
        .or_else(|| {
            let (text, _) = text.rsplit_once(CLOSURE)?;
            text.strip_suffix('c').or_else(|| text.strip_suffix("XE"))
        })?;
    Parser::after(text, types)?.results(getter.is_some())
}

impl Parser<'_> {
    /// Reads the results from the name of a function, an initializer or a getter.
    pub(super) fn results(mut self, is_getter: bool) -> Option<RegSet> {
        let mut can_throw = false;
        let result = if is_getter {
            vec![self.pop_type()?]
        } else {
            if matches!(self.stack.last()?, Node::Signature(_)) {
                self.stack.pop();
            }
            while let Some(&Node::Effect(effect)) = self.stack.last() {
                self.stack.pop();
                match effect {
                    'K' => can_throw = true,
                    'b' => {}
                    _ => return None,
                }
            }
            self.pop_params()?;
            self.pop_params()?
        };
        let values: Vec<_> = result.iter().flat_map(Type::values).collect::<Option<_>>()?;
        (values.len() < 2 || !values.iter().any(|value| value.is_maybe_large)).then_some(())?;
        // Objects are returned in a register instead of memory. The name does not tell if a
        // protocol is only for classes.
        let can_be_object = self.has_associated_type || self.stack.iter().any(is_protocol);
        (!can_be_object || !values.iter().any(|value| value.is_address)).then_some(())?;
        let direct = values.into_iter().filter(|value| !value.is_address).collect();
        let registers = Layout::of_struct(direct).registers();
        let mut results = if can_throw { ERROR } else { RegSet::EMPTY };
        if !registers.is_indirect() {
            results |= first(registers.integers.len(), RegSet::gp);
            results |= first(registers.floats, RegSet::vec);
        }
        Some(results)
    }
}

fn is_protocol(node: &Node) -> bool {
    matches!(node, Node::Type(Type { kind: Kind::Protocol, .. }))
}

/// The registers of this many arguments or results.
pub(in crate::swift) fn first(count: usize, registers: fn(RangeInclusive<u8>) -> RegSet) -> RegSet {
    match count.checked_sub(1) {
        Some(last) => registers(0..=last as u8),
        None => RegSet::EMPTY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_from_names() {
        let known = [
            ("$s7Library4MakeP5countSiyFTq", Some(first(1, RegSet::gp))),
            ("$s7Library4MakeP4nameSSyKFTq", Some(first(2, RegSet::gp) | ERROR)),
            ("$s7Library4MakeP4stopyyFTq", Some(RegSet::EMPTY)),
            ("$s7Library4copyyxxlF", Some(RegSet::EMPTY)),
            ("$s7Library4MakeP4pathxSS_tcfCTq", None),
            ("$s7Library4MakeP4bothx_SityFTq", None),
            ("$s7Library4MakeP4next7ElementQzyFTq", None),
        ];
        for (name, expected) in known {
            assert_eq!(results(name, &OwnTypes::default()), expected, "{name}");
        }
    }
}
