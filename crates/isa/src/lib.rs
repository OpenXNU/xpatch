#![forbid(unsafe_code)]

pub mod add_sub;
pub mod atomic;
pub mod branch;
pub mod case;
pub mod cond;
pub mod coverage;
pub mod cssc;
mod effects;
pub mod float;
pub mod load_store;
pub mod logic;
pub mod mul_div;
pub mod simd;
pub mod system;
pub mod tagging;

use arm64::{DecodeError, PhysReg, Reg};
use ir::{IrBuilder, Label, LiftEnv, LiftError, Resolver, Val};

pub use case::{CaseKind, TestCase, VarField};
pub use coverage::{ClassCoverage, FormEntry};
pub use effects::{BranchKind, Effects};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insn {
    AddSub(add_sub::AddSub),
    Logic(logic::Logic),
    MulDiv(mul_div::MulDiv),
    Cond(cond::CondOp),
    Branch(branch::Branch),
    LoadStore(load_store::LoadStore),
    Float(float::FloatOp),
    Simd(simd::SimdOp),
    Atomic(atomic::AtomicOp),
    System(system::SysOp),
    Cssc(cssc::Cssc),
    Tagging(tagging::Tagging),
}

/// Whether the instruction reads or changes the rounding mode or the exception flags.
#[must_use]
pub fn uses_fp_environment(insn: Insn) -> bool {
    use system::{SysOp, UserSysReg};
    matches!(
        insn,
        Insn::System(
            SysOp::Mrs { reg: UserSysReg::Fpcr | UserSysReg::Fpsr, .. }
                | SysOp::Msr { reg: UserSysReg::Fpcr | UserSysReg::Fpsr, .. }
        )
    )
}

fn reads_fp_flags(insn: Insn) -> bool {
    use system::{SysOp, UserSysReg};
    matches!(insn, Insn::System(SysOp::Mrs { reg: UserSysReg::Fpsr, .. }))
}

/// Whether the instruction sets `fpsr.QC` if the result does not fit.
fn sets_saturation_flag(insn: Insn) -> bool {
    matches!(insn, Insn::Simd(op) if op.saturates())
}

/// Decodes a list of addresses and instructions.
#[must_use]
pub fn decode_function(words: &[(u64, u32)]) -> Vec<Result<Insn, DecodeError>> {
    let mut insns: Vec<_> = words.iter().map(|&(addr, word)| decode(addr, word)).collect();
    if insns.iter().flatten().any(|&insn| reads_fp_flags(insn)) {
        for (insn, &(addr, word)) in insns.iter_mut().zip(words) {
            if insn.as_ref().is_ok_and(|&insn| sets_saturation_flag(insn)) {
                *insn = Err(DecodeError::new(addr, word, "fpsr.QC is not supported"));
            }
        }
    }
    use_link_register(words, &mut insns);
    insns
}

/// Functions written in assembly can keep the return address in another register while they call
/// functions that do not change it.
fn use_link_register(words: &[(u64, u32)], insns: &mut [Result<Insn, DecodeError>]) {
    const SAVE_LINK_REGISTER: u32 = 0xaa1e_03e0;
    for i in 0..insns.len() {
        let Ok(Insn::Branch(branch::Branch::Ret { rn })) = insns[i] else {
            continue;
        };
        if rn == Reg::LR {
            continue;
        }
        let save = SAVE_LINK_REGISTER | u32::from(rn.index());
        let is_changed = |(insn, &(addr, word)): (&Result<Insn, DecodeError>, &(u64, u32))| {
            let writes =
                |insn: &Insn| probe(addr, *insn).trace.writes.contains(PhysReg::Gp(rn.index()));
            word != save && insn.as_ref().is_ok_and(writes)
        };
        let is_saved = words.iter().any(|&(_, word)| word == save);
        let (addr, word) = words[i];
        insns[i] = if is_saved && !insns.iter().zip(words).any(is_changed) {
            Ok(Insn::Branch(branch::Branch::Ret { rn: Reg::LR }))
        } else {
            Err(DecodeError::new(addr, word, "return to an address in another register"))
        };
    }
}

pub fn decode(addr: u64, word: u32) -> Result<Insn, DecodeError> {
    if let Some(i) = tagging::decode::decode(word) {
        return Ok(Insn::Tagging(i));
    }
    if let Some(i) = system::decode::decode(addr, word)? {
        return Ok(Insn::System(i));
    }
    if let Some(i) = branch::decode::decode(addr, word)? {
        return Ok(Insn::Branch(i));
    }
    if let Some(i) = atomic::decode::decode(addr, word)? {
        return Ok(Insn::Atomic(i));
    }
    if let Some(i) = load_store::decode::decode(addr, word)? {
        return Ok(Insn::LoadStore(i));
    }
    if let Some(i) = add_sub::decode::decode(addr, word)? {
        return Ok(Insn::AddSub(i));
    }
    if let Some(i) = logic::decode::decode(addr, word)? {
        return Ok(Insn::Logic(i));
    }
    if let Some(i) = mul_div::decode::decode(addr, word)? {
        return Ok(Insn::MulDiv(i));
    }
    if let Some(i) = cond::decode::decode(addr, word)? {
        return Ok(Insn::Cond(i));
    }
    if let Some(i) = float::decode::decode(addr, word)? {
        return Ok(Insn::Float(i));
    }
    if let Some(i) = simd::decode::decode(addr, word)? {
        return Ok(Insn::Simd(i));
    }
    if let Some(i) = cssc::decode::decode(word) {
        return Ok(Insn::Cssc(i));
    }
    Err(DecodeError::new(addr, word, "unsupported arm64 instruction"))
}

pub fn lift(insn: Insn, env: &mut LiftEnv, res: &mut dyn Resolver) -> Result<(), LiftError> {
    match insn {
        Insn::AddSub(i) => add_sub::lift::lift(i, env, res),
        Insn::Logic(i) => logic::lift::lift(i, env),
        Insn::MulDiv(i) => mul_div::lift::lift(i, env),
        Insn::Cond(i) => cond::lift::lift(i, env),
        Insn::Branch(i) => branch::lift::lift(i, env, res),
        Insn::LoadStore(i) => load_store::lift::lift(i, env, res),
        Insn::Float(i) => float::lift::lift(i, env),
        Insn::Simd(i) => simd::lift::lift(i, env),
        Insn::Atomic(i) => atomic::lift::lift(i, env),
        Insn::System(i) => system::lift::lift(i, env),
        Insn::Tagging(i) => tagging::lift::lift(i, env),
        Insn::Cssc(i) => {
            cssc::lift::lift(i, env);
            Ok(())
        }
    }
}

#[must_use]
pub fn probe(addr: u64, insn: Insn) -> Effects {
    let mut env = LiftEnv::new(IrBuilder::without_text());
    env.addr = addr;
    let mut res = ProbeResolver { branch: BranchKind::Fallthrough };
    let _ = lift(insn, &mut env, &mut res);
    let branch = match res.branch {
        BranchKind::Fallthrough if env.terminated => BranchKind::Trap,
        branch => branch,
    };
    Effects { trace: env.trace, branch }
}

struct ProbeResolver {
    branch: BranchKind,
}

impl Resolver for ProbeResolver {
    fn pc_rel_addr(&mut self, ir: &mut IrBuilder, _target: u64) -> Result<Val, LiftError> {
        Ok(ir.fresh())
    }
    fn emit_jump(&mut self, _env: &mut LiftEnv, target: u64) -> Result<(), LiftError> {
        self.branch = BranchKind::Jump(target);
        Ok(())
    }
    fn emit_cond_jump(
        &mut self,
        _env: &mut LiftEnv,
        _taken: Val,
        target: u64,
        _fall: Label,
    ) -> Result<(), LiftError> {
        self.branch = BranchKind::CondJump(target);
        Ok(())
    }
    fn emit_call(&mut self, _env: &mut LiftEnv, target: u64, tail: bool) -> Result<(), LiftError> {
        self.branch = if tail { BranchKind::Jump(target) } else { BranchKind::Call(target) };
        Ok(())
    }
    fn emit_indirect(
        &mut self,
        _env: &mut LiftEnv,
        _target: Val,
        tail: bool,
    ) -> Result<(), LiftError> {
        self.branch = if tail {
            BranchKind::JumpIndirect
        } else {
            BranchKind::CallIndirect { returns: true }
        };
        Ok(())
    }
    fn emit_ret(&mut self, _env: &mut LiftEnv) {
        self.branch = BranchKind::Ret;
    }
}

#[must_use]
pub fn all_cases() -> Vec<&'static TestCase> {
    let groups: &[&[TestCase]] = &[
        add_sub::cases::CASES,
        logic::cases::CASES,
        mul_div::cases::CASES,
        cond::cases::CASES,
        branch::cases::CASES,
        load_store::cases::CASES,
        float::cases::CASES,
        simd::cases::CASES,
        simd::cases_sat_crypto::CASES,
        atomic::cases::CASES,
        system::cases::CASES,
        tagging::cases::CASES,
    ];
    groups.iter().flat_map(|g| g.iter()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use branch::Branch;

    const SAVE: u32 = 0xaa1e_03ef;
    const CALL: u32 = 0x9400_0010;
    const CHANGE: u32 = 0xd280_000f;
    const RETURN: u32 = 0xd65f_01e0;

    fn last(words: [u32; 3]) -> Option<Insn> {
        let words: Vec<_> = (0x1000..).step_by(4).zip(words).collect();
        decode_function(&words).pop()?.ok()
    }

    #[test]
    fn return_address_can_be_kept_in_another_register() {
        let ret = Insn::Branch(Branch::Ret { rn: Reg::LR });
        assert_eq!(last([SAVE, CALL, RETURN]), Some(ret));
        assert_eq!(last([SAVE, CHANGE, RETURN]), None);
        assert_eq!(last([CALL, CALL, RETURN]), None);
    }
}
