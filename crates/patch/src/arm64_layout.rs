use crate::llvm_types::{LlvmType, Value, read_signature};
use arm64::{PhysReg, RegSet};

const GP_ARG_REGS: u8 = 8;
const FP_ARG_REGS: u8 = 8;
const RESULT_POINTER: PhysReg = PhysReg::Gp(8);
const STACK_ALIGN: u32 = 16;
const POINTER_BYTES: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Gp { first: u8, count: u8 },
    Fp { first: u8, count: u8, elem_bytes: u32 },
    Stack { offset: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Param {
    pub place: Place,
    /// The place holds the address of the value.
    pub by_ref: bool,
    /// The caller has to extend the value to the whole register.
    pub extended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ret {
    Void,
    /// The caller passes the address in x8.
    Memory,
    Regs {
        place: Place,
        extended: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Arm64Layout {
    pub params: Vec<Param>,
    pub ret: Ret,
    pub arg_regs: RegSet,
    pub ret_regs: RegSet,
    pub stack_bytes: u32,
    pub variadic_offset: Option<u32>,
}

impl Arm64Layout {
    #[must_use]
    pub fn uses_stack(&self) -> bool {
        self.stack_bytes > 0 || self.variadic_offset.is_some()
    }
}

/// `param_bytes` are the sizes of the C types, because a large struct and a pointer look the
/// same in LLVM IR.
pub fn read_layout(
    ir: &str,
    name: &str,
    param_bytes: &[u64],
    variadic: bool,
) -> Result<Arm64Layout, String> {
    let signature = read_signature(ir, name).ok_or("cannot read its LLVM IR declaration")?;
    let mut params = signature.params.as_slice();
    let mut arg_regs = RegSet::EMPTY;
    let mut ret = place_ret(&signature.ret)?;
    if let Some((first, rest)) = params.split_first()
        && first.attributes.iter().any(|a| a.starts_with("sret"))
    {
        params = rest;
        arg_regs.insert(RESULT_POINTER);
        ret = Ret::Memory;
    }
    if params.len() != param_bytes.len() {
        return Err("arm64 passes a different number of arguments".to_string());
    }

    let mut allocator = Allocator::default();
    let params = params
        .iter()
        .zip(param_bytes)
        .map(|(value, &bytes)| {
            Ok(Param {
                place: allocator.place(&value.ty)?,
                by_ref: value.ty == LlvmType::Ptr && bytes > POINTER_BYTES.into(),
                extended: is_extended(value),
            })
        })
        .collect::<Result<Vec<Param>, String>>()?;
    for param in &params {
        arg_regs |= param.place.regs();
    }
    let ret_regs = match ret {
        Ret::Regs { place, .. } => place.regs(),
        Ret::Void | Ret::Memory => RegSet::EMPTY,
    };
    let stack_bytes = allocator.stack.next_multiple_of(STACK_ALIGN);
    let variadic_offset = variadic.then(|| allocator.stack.next_multiple_of(POINTER_BYTES));
    Ok(Arm64Layout { params, ret, arg_regs, ret_regs, stack_bytes, variadic_offset })
}

impl Place {
    fn regs(self) -> RegSet {
        match self {
            Self::Gp { first, count } => RegSet::gp(first..=first + count - 1),
            Self::Fp { first, count, .. } => RegSet::vec(first..=first + count - 1),
            Self::Stack { .. } => RegSet::EMPTY,
        }
    }
}

fn is_extended(value: &Value) -> bool {
    value.attributes.iter().any(|a| a == "signext" || a == "zeroext")
}

fn place_ret(value: &Value) -> Result<Ret, String> {
    if value.ty == LlvmType::Void {
        return Ok(Ret::Void);
    }
    let place = match value.ty.as_fp_elements() {
        Some((count, elem_bytes)) => Place::Fp { first: 0, count, elem_bytes },
        None => Place::Gp { first: 0, count: gp_class(&value.ty)?.count },
    };
    Ok(Ret::Regs { place, extended: is_extended(value) })
}

struct GpClass {
    count: u8,
    bytes: u32,
    align: u32,
}

fn gp_class(ty: &LlvmType) -> Result<GpClass, String> {
    match ty {
        LlvmType::Ptr => Ok(GpClass { count: 1, bytes: POINTER_BYTES, align: POINTER_BYTES }),
        LlvmType::Int { bits } if *bits <= 64 => {
            let bytes = bits.div_ceil(u8::BITS).next_power_of_two();
            Ok(GpClass { count: 1, bytes, align: bytes })
        }
        LlvmType::Int { bits: 128 } => Ok(GpClass { count: 2, bytes: 16, align: 16 }),
        LlvmType::Array { count: 2, elem }
            if matches!(**elem, LlvmType::Ptr | LlvmType::Int { bits: 64 }) =>
        {
            Ok(GpClass { count: 2, bytes: 16, align: 8 })
        }
        other => Err(format!("arm64 passes a type that is not supported ({other:?})")),
    }
}

/// Apple packs stack arguments with their natural size and alignment.
#[derive(Default)]
struct Allocator {
    gp: u8,
    fp: u8,
    stack: u32,
}

impl Allocator {
    fn place(&mut self, ty: &LlvmType) -> Result<Place, String> {
        if let Some((count, elem_bytes)) = ty.as_fp_elements() {
            if self.fp + count <= FP_ARG_REGS {
                let first = self.fp;
                self.fp += count;
                return Ok(Place::Fp { first, count, elem_bytes });
            }
            self.fp = FP_ARG_REGS;
            return Ok(self.push(u32::from(count) * elem_bytes, elem_bytes));
        }
        let class = gp_class(ty)?;
        if self.gp + class.count <= GP_ARG_REGS {
            let first = self.gp;
            self.gp += class.count;
            return Ok(Place::Gp { first, count: class.count });
        }
        self.gp = GP_ARG_REGS;
        Ok(self.push(class.bytes, class.align))
    }

    fn push(&mut self, bytes: u32, align: u32) -> Place {
        let offset = self.stack.next_multiple_of(align);
        self.stack = offset + bytes;
        Place::Stack { offset }
    }
}
