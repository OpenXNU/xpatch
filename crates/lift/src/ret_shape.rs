use arm64::{PhysReg, RegSet};
use ir::{IrBuilder, IrType, Slot, Val};
use std::collections::BTreeSet;

/// Returns up to four integers and four vectors in registers.
pub const CONVENTION: &str = "swiftcc";

pub struct RetShape {
    regs: Vec<PhysReg>,
}

impl RetShape {
    pub fn new(regs: RegSet) -> Self {
        Self { regs: regs.iter().collect() }
    }

    pub fn llvm_type(&self) -> String {
        match self.regs.as_slice() {
            [] => "void".to_string(),
            [reg] => reg_type(*reg).to_string(),
            regs => {
                let vectors = regs.iter().filter(|reg| matches!(reg, PhysReg::Vec(_))).count();
                format!("%results_{}_{vectors}", regs.len() - vectors)
            }
        }
    }

    /// The definition of the type, if it has a name.
    pub fn type_definition(&self) -> Option<String> {
        let fields: Vec<String> = self.regs.iter().map(|&r| reg_type(r).to_string()).collect();
        let is_named = fields.len() > 1;
        is_named.then(|| format!("{} = type {{ {} }}", self.llvm_type(), fields.join(", ")))
    }

    /// The start of the definition of a function.
    pub fn definition(&self) -> String {
        format!("{CONVENTION} {}", self.llvm_type())
    }

    pub fn emit_ret(&self, ir: &mut IrBuilder) {
        let ty = self.llvm_type();
        match self.regs.as_slice() {
            [] => ir.ret(format_args!("void")),
            [reg] => {
                let val = ir.load_slot(*reg);
                ir.ret(format_args!("{ty} {val}"));
            }
            regs => {
                let mut all = Val::Undef;
                for (i, &reg) in regs.iter().enumerate() {
                    let val = ir.load_slot(reg);
                    let field = reg_type(reg);
                    all = ir.emit_val(format_args!("insertvalue {ty} {all}, {field} {val}, {i}"));
                }
                ir.ret(format_args!("{ty} {all}"));
            }
        }
    }

    pub fn emit_call(
        &self,
        ir: &mut IrBuilder,
        start: u64,
        args: &[String],
    ) -> Vec<(PhysReg, Val)> {
        let ty = self.llvm_type();
        let call = format!("{CONVENTION} {ty} @{}({})", direct_symbol(start), args.join(", "));
        self.emit_results(ir, &call)
    }

    /// Emits a call and returns the registers with results.
    pub fn emit_results(&self, ir: &mut IrBuilder, call: &str) -> Vec<(PhysReg, Val)> {
        let ty = self.llvm_type();
        match self.regs.as_slice() {
            [] => {
                ir.call_void(format_args!("{call}"));
                Vec::new()
            }
            [reg] => vec![(*reg, ir.call(format_args!("{call}")))],
            regs => {
                let all = ir.call(format_args!("{call}"));
                let field = |(i, &reg): (usize, &PhysReg)| {
                    (reg, ir.emit_val(format_args!("extractvalue {ty} {all}, {i}")))
                };
                regs.iter().enumerate().map(field).collect()
            }
        }
    }
}

/// LLVM has to know the types before anything uses them.
pub fn emit_result_types(
    ir: &mut IrBuilder,
    shapes: impl Iterator<Item = RetShape>,
    of_pointers: RetShape,
) {
    let types: BTreeSet<String> =
        shapes.chain([of_pointers]).filter_map(|shape| shape.type_definition()).collect();
    types.iter().for_each(|definition| ir.raw_line(definition));
}

pub fn reg_type(reg: PhysReg) -> IrType {
    Slot::from(reg).ty()
}

pub fn direct_symbol(start: u64) -> String {
    format!("d_{start:x}")
}
