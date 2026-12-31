//! The arguments of a function from the types in its name.
use super::layout::{Layout, POINTER_BYTES, Registers};
use super::types::{Kind, Type};
use super::{Node, Parser};

/// Values after these are passed on the stack, in the same place as integers.
const MAX_FLOATS: usize = 8;
const MAX_VALUES: usize = 4;
/// Functions of a protocol also get the type and its conformance.
const WITNESS_ARGS: usize = 2;

/// The arguments of a function that are passed like integers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwiftArgs {
    /// The size of each one, in order. There are several possibilities if the name does not tell
    /// everything, and none if it contains unknown types.
    pub sizes: Vec<Vec<u32>>,
    /// There are not more than this.
    pub most: Option<usize>,
    /// The number of arguments in floating-point registers.
    pub floats: usize,
    /// The callers in the library can pass more arguments than the name tells.
    pub can_have_more: bool,
}

impl SwiftArgs {
    /// Only a function that can change a struct or enum gets a pointer to it.
    pub(crate) fn set_changes_self(&mut self) {
        if let [_, _] = self.sizes[..] {
            self.sizes.remove(0);
        }
    }

    fn add(&mut self, values: Option<Registers>) {
        let count = values.as_ref().map_or(MAX_VALUES, |values| values.integers.len());
        self.most = self.most.map(|most| most + count);
        match values {
            Some(values) => {
                self.sizes.iter_mut().for_each(|sizes| sizes.extend(&values.integers));
            }
            None => self.sizes.clear(),
        }
    }

    fn add_params(&mut self, params: &[Type]) {
        for value in params.iter().flat_map(Type::values) {
            let registers = value.map(|value| passed(&value));
            self.floats += registers.as_ref().map_or(0, |registers| registers.floats);
            self.add(registers);
        }
    }

    fn add_pointers(&mut self, count: usize) {
        self.add(Some(Registers { integers: vec![POINTER_BYTES; count], floats: 0 }));
    }
}

impl Parser<'_> {
    pub(super) fn closure(mut self, can_have_more: bool) -> Option<SwiftArgs> {
        let (params, result, is_async) = self.pop_signature()?;
        is_async.then_some(())?;
        let mut args =
            SwiftArgs { sizes: vec![Vec::new()], most: Some(0), can_have_more, floats: 0 };
        args.add(result_pointers(&result, is_async));
        args.add_params(&params);
        (args.floats <= MAX_FLOATS).then_some(args)
    }

    /// The name of a witness starts with the type and its protocol.
    pub(super) fn function(mut self, is_static: bool, is_witness: bool) -> Option<SwiftArgs> {
        let signature = match self.stack.last()? {
            &Node::Signature(pointers) => {
                self.stack.pop();
                Some(pointers)
            }
            _ => None,
        };
        let (params, result, is_async) = self.pop_signature()?;
        if !matches!(self.stack.last()?, Node::Empty) {
            for _ in &params {
                matches!(self.stack.pop()?, Node::First | Node::Identifier(_)).then_some(())?;
            }
        } else {
            self.stack.pop();
        }
        let context = self.pop_context(is_static)?;
        (self.stack.is_empty() != is_witness).then_some(())?;

        let mut args =
            SwiftArgs { sizes: vec![Vec::new()], most: Some(0), can_have_more: false, floats: 0 };
        args.add(result_pointers(&result, is_async));
        args.add_params(&params);
        // Generic parameters can also come from the class or from other arguments.
        let has_metadata = params.iter().any(|param| param.has_metadata);
        args.add_pointers(signature.unwrap_or(0));
        if signature.is_some() && (context.is_some() || has_metadata) {
            args.sizes.clear();
        }
        self.add_context(&mut args, context, is_static)?;
        (args.floats <= MAX_FLOATS).then_some(args)
    }

    /// The name of a getter ends with the type of the variable.
    pub(super) fn getter(mut self, is_static: bool, is_witness: bool) -> Option<SwiftArgs> {
        let result = vec![self.pop_type()?];
        let context = self.pop_context(is_static)?;
        (self.stack.is_empty() != is_witness).then_some(())?;
        self.accessor_arguments(&[], &result, context, is_static)
    }

    /// The getter of a subscript without labels.
    pub(super) fn subscript(mut self, is_static: bool, is_witness: bool) -> Option<SwiftArgs> {
        let (params, result, is_async) = self.pop_signature()?;
        if matches!(self.stack.last()?, Node::Empty) {
            self.stack.pop();
        }
        let context = self.pop_type()?;
        (!is_async && self.stack.is_empty() != is_witness).then_some(())?;
        self.accessor_arguments(&params, &result, Some(context), is_static)
    }

    fn accessor_arguments(
        &self,
        params: &[Type],
        result: &[Type],
        context: Option<Type>,
        is_static: bool,
    ) -> Option<SwiftArgs> {
        let mut args = SwiftArgs { sizes: vec![Vec::new()], most: Some(0), ..SwiftArgs::default() };
        args.add(result_pointers(result, false));
        args.add_params(params);
        self.add_context(&mut args, context, is_static)?;
        (args.floats <= MAX_FLOATS).then_some(args)
    }

    /// The type that a function or variable belongs to, after its name.
    fn pop_context(&mut self, is_static: bool) -> Option<Option<Type>> {
        matches!(self.stack.pop()?, Node::Identifier(_)).then_some(())?;
        match self.stack.pop()? {
            Node::Identifier(_) if !is_static => Some(None),
            Node::Type(ty) => Some(Some(ty)),
            _ => None,
        }
    }

    fn add_context(
        &self,
        args: &mut SwiftArgs,
        context: Option<Type>,
        is_static: bool,
    ) -> Option<()> {
        if context.as_ref().is_some_and(|ty| ty.is_maybe_generic) {
            args.sizes.clear();
            args.most = None;
        }
        // An empty struct is not passed at all, or as a pointer in x20.
        let is_empty =
            |ty: &Type| ty.path.as_ref().is_some_and(|path| self.types.is_empty_struct(path));
        let context = context.filter(|ty| !is_empty(ty));
        match context.filter(|ty| !is_static || matches!(ty.kind, Kind::Protocol)) {
            Some(context) => add_self(args, &context),
            None => Some(()),
        }
    }
}

fn passed(value: &Layout) -> Registers {
    let registers = value.registers();
    if value.is_address || registers.is_indirect() {
        Layout::address().registers()
    } else {
        registers
    }
}

/// Objects and pointers to values have their own register.
fn add_self(args: &mut SwiftArgs, context: &Type) -> Option<()> {
    match context.kind {
        Kind::Class => {}
        Kind::Protocol => args.add_pointers(WITNESS_ARGS),
        _ => {
            let Some(layout) = context.layout() else {
                args.add(None);
                return Some(());
            };
            let registers = layout.registers();
            if layout.is_address || registers.is_indirect() {
                return Some(());
            }
            if registers.floats > 0 {
                return None;
            }
            let changes_self = args.sizes.clone();
            args.add(Some(registers));
            args.sizes.extend(changes_self);
        }
    }
    Some(())
}

/// Results in memory are passed as pointers. In functions that are not async, the pointer has its
/// own register if there are no other results.
fn result_pointers(result: &[Type], is_async: bool) -> Option<Registers> {
    let values: Vec<_> = result.iter().flat_map(Type::values).collect::<Option<_>>()?;
    (values.len() < 2 || !values.iter().any(|value| value.is_maybe_large)).then_some(())?;
    let (indirect, direct): (Vec<_>, Vec<_>) =
        values.into_iter().partition(|value| value.is_address);
    let mut pointers = indirect.len();
    let direct = Layout::of_struct(direct).registers();
    let mut has_direct = !direct.integers.is_empty() || direct.floats > 0;
    if direct.is_indirect() {
        (pointers == 0).then_some(())?;
        has_direct = false;
        pointers = 1;
    }
    let has_own_register = !is_async && !has_direct && pointers == 1;
    let count = if has_own_register { 0 } else { pointers };
    Some(Registers { integers: vec![POINTER_BYTES; count], floats: 0 })
}

#[cfg(test)]
mod tests {
    use crate::swift::mangling::arguments;
    use crate::swift::own_types::OwnTypes;

    /// The expected sizes are from the LLVM IR of the Swift compiler.
    #[test]
    fn arguments_from_names() {
        let known: [(&str, &[u32]); 12] = [
            ("$s7Library5eightyS2i_S7itYaF", &[8; 8]),
            ("$s7Library7vectorsySd_SdtSd_SfSd_S2dttYaF", &[]),
            ("$s7Library7genericySayxGx_xxYaKXEtYaKs8SendableRzlF", &[8; 4]),
            ("$s7Library9callEightyS3i_S7itYaKXEYaKF", &[8, 8]),
            ("$s7Library6ScreenC4drawyySSYaF", &[8, 8]),
            ("$s7Library8callbackySiyySiccYaF", &[8, 8]),
            (
                "$s3Lib21f268longNameWithWords____2l4Si_ypts5Int32V_AA1KCmS2idSbSgtKF",
                &[8, 4, 8, 8, 8, 1],
            ),
            (
                "$s3Lib6f253_x2l0__Si_yptSS_Sb_s4Int8VtSit_SSSiYaKXESayxGtSeRzSERzlF",
                &[8, 8, 8, 1, 1, 8, 8, 8, 8, 8, 8, 8],
            ),
            ("$s3Lib4f280_2l1Si_yptSid_yycSgtF", &[8; 4]),
            ("$s3Lib3f31Si_yptyF", &[8]),
            ("$ss23CustomStringConvertibleP11descriptionSSvgTj", &[8, 8]),
            ("$ss6HasherV5_hash4seed_S2i_s6UInt64VtFZ", &[8, 8]),
        ];
        for (name, args) in known {
            let found = arguments(name, &OwnTypes::default()).unwrap();
            assert_eq!(found.sizes, [args], "{name}");
        }
        for unknown in ["$s7Library7LengthsV4loadySiSSYaKF", "$s7Library5ShapeMp", "$s", "$s9"] {
            let found = arguments(unknown, &OwnTypes::default()).unwrap_or_default();
            assert!(found.sizes.is_empty(), "{unknown}");
        }
    }
}
