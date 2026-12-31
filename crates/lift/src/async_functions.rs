use crate::ret_shape::reg_type;
use abi::{AsyncArgs, FnPlan};
use arm64::{PhysReg, RegSet};
use core::fmt;
use ir::{IrBuilder, IrType, Val};

const SELF: PhysReg = PhysReg::Gp(20);
const CONTEXT: PhysReg = PhysReg::Gp(22);
const IN_REGISTERS: RegSet = RegSet::gp(0..=5);
const FIRST_ON_STACK: PhysReg = PhysReg::Gp(6);
const SECOND_ON_STACK: PhysReg = PhysReg::Gp(7);
const VECTORS: RegSet = RegSet::vec(0..=7);
/// The compiler for `x86_64` uses this calling convention for async functions.
const CONVENTION: &str = "swifttailcc";

#[derive(Clone, Copy)]
enum Param {
    Reg(PhysReg),
    Stack { offset: u32, ty: IrType },
}

impl fmt::Display for Param {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reg(reg) => write!(f, "%p_{reg}"),
            Self::Stack { offset, .. } => write!(f, "%stack_{offset}"),
        }
    }
}

/// The registers that are always passed do not cost anything if their values are not defined.
/// The others are on the stack, so callers and functions have to agree about them.
fn params(args: &AsyncArgs) -> impl Iterator<Item = Param> {
    let has_slots = !args.slots.is_empty();
    let has_second = has_slots || args.regs.contains(SECOND_ON_STACK);
    let has_first = has_second || args.regs.contains(FIRST_ON_STACK);
    let on_stack = [(FIRST_ON_STACK, has_first), (SECOND_ON_STACK, has_second)];
    let on_stack = on_stack.into_iter().filter(|&(_, used)| used).map(|(reg, _)| reg);
    let slots =
        args.slots.iter().map(|(offset, bytes)| Param::Stack { offset, ty: slot_type(bytes) });
    IN_REGISTERS
        .iter()
        .chain(on_stack)
        .map(Param::Reg)
        .chain(slots)
        .chain(VECTORS.iter().chain([SELF, CONTEXT]).map(Param::Reg))
}

const fn slot_type(bytes: u32) -> IrType {
    match bytes {
        1 => IrType::I8,
        2 => IrType::I16,
        4 => IrType::I32,
        _ => IrType::I64,
    }
}

fn attribute(param: Param) -> Option<&'static str> {
    match param {
        Param::Reg(SELF) => Some("swiftself"),
        Param::Reg(CONTEXT) => Some("swiftasync"),
        _ => None,
    }
}

pub fn definition(symbol: &str, args: &AsyncArgs) -> String {
    let params: Vec<String> = params(args)
        .map(|param| match (attribute(param), param) {
            (Some(attribute), _) => format!("ptr {attribute} {param}.ptr"),
            (None, Param::Reg(reg)) => format!("{} {param}", reg_type(reg)),
            (None, Param::Stack { ty, .. }) => format!("{ty} {param}"),
        })
        .collect();
    format!("{CONVENTION} void @{symbol}({})", params.join(", "))
}

/// Gives the arguments the names that they have in other functions.
pub fn emit_params(ir: &mut IrBuilder, plan: &FnPlan, args: &AsyncArgs, caller_args: &str) {
    for param in params(args).filter(|&param| attribute(param).is_some()) {
        ir.raw_line(&format!("  {param} = ptrtoint ptr {param}.ptr to i64"));
    }
    if plan.caller_arg_bytes == 0 {
        return;
    }
    let bytes = plan.caller_arg_bytes;
    ir.raw_line(&format!("  %{caller_args} = alloca [{bytes} x i8], align {}", abi::STACK_ALIGN));
    for param in params(args) {
        if let Param::Stack { offset, ty } = param {
            let ptr = ir.ptr_offset(format_args!("%{caller_args}"), offset);
            ir.emit_void(format_args!("store {ty} {param}, ptr {ptr}, align 1"));
        }
    }
}

pub fn has_param(args: &AsyncArgs, reg: PhysReg) -> bool {
    params(args).any(|param| matches!(param, Param::Reg(passed) if passed == reg))
}

/// `address` returns where the stack argument with this offset is.
pub fn emit_call(
    ir: &mut IrBuilder,
    target: &str,
    args: &AsyncArgs,
    known: RegSet,
    is_jump: bool,
    mut address: impl FnMut(&mut IrBuilder, u32) -> Val,
) {
    let mut values = Vec::new();
    for param in params(args) {
        let value = match param {
            Param::Reg(reg) if !known.contains(reg) || !args.regs.contains(reg) => {
                let ty =
                    if attribute(param).is_some() { "ptr" } else { &reg_type(reg).to_string() };
                format!(
                    "{ty} {}poison",
                    attribute(param).map_or(String::new(), |a| format!("{a} "))
                )
            }
            Param::Reg(reg) => {
                let value = ir.load_slot(reg);
                match attribute(param) {
                    Some(attribute) => format!("ptr {attribute} {}", ir.int_to_ptr(value)),
                    None => format!("{} {value}", reg_type(reg)),
                }
            }
            Param::Stack { offset, ty } => {
                let ptr = address(ir, offset);
                format!("{ty} {}", ir.emit_val(format_args!("load {ty}, ptr {ptr}, align 1")))
            }
        };
        values.push(value);
    }
    let kind = if is_jump { "musttail call" } else { "call" };
    ir.emit_void(format_args!("{kind} {CONVENTION} void {target}({})", values.join(", ")));
}
