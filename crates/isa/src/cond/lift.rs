use super::{CcmpRhs, CondOp, CsKind, Nzcv};
use ir::ops::BinOp;
use ir::{Flags, IrType, LiftEnv, LiftError};

pub fn lift(insn: CondOp, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        CondOp::Select { width, kind, rd, rn, rm, cond } => {
            lift_select(env, width, kind, rd, rn, rm, cond)
        }
        CondOp::Ccmp { width, add, rn, rhs, nzcv, cond } => {
            lift_ccmp(env, width, add, rn, rhs, nzcv, cond)
        }
        CondOp::Cfinv => {
            let mut f = env.read_flags();
            f.c = env.ir.not(IrType::I1, f.c);
            env.write_flags(f);
        }
        CondOp::Axflag => lift_axflag(env),
        CondOp::Xaflag => lift_xaflag(env),
    }
    Ok(())
}

fn lift_select(
    env: &mut LiftEnv,
    width: arm64::Width,
    kind: CsKind,
    rd: arm64::Reg,
    rn: arm64::Reg,
    rm: arm64::Reg,
    cond: arm64::Cond,
) {
    let ty = IrType::from_width(width);
    let a = env.read_gp(rn, width);
    let b = env.read_gp(rm, width);
    let alt = match kind {
        CsKind::Sel => b,
        CsKind::Inc => env.ir.binop(BinOp::Add, ty, b, 1),
        CsKind::Inv => env.ir.not(ty, b),
        CsKind::Neg => env.ir.neg(ty, b),
    };
    let take_a = env.eval_cond(cond);
    let out = env.ir.select(take_a, ty, a, alt);
    env.write_gp(rd, width, out);
}

fn lift_ccmp(
    env: &mut LiftEnv,
    width: arm64::Width,
    add: bool,
    rn: arm64::Reg,
    rhs: CcmpRhs,
    nzcv: Nzcv,
    cond: arm64::Cond,
) {
    let ty = IrType::from_width(width);
    let take = env.eval_cond(cond);
    let a = env.read_gp(rn, width);
    let b = match rhs {
        CcmpRhs::Reg(rm) => env.read_gp(rm, width),
        CcmpRhs::Imm(imm) => imm.into(),
    };
    if add {
        env.set_add_flags(ty, a, b);
    } else {
        env.set_sub_flags(ty, a, b);
    }
    let compared = env.read_flags();
    let mut pick = |flag, otherwise: bool| env.ir.select(take, IrType::I1, flag, otherwise);
    let flags = Flags {
        n: pick(compared.n, nzcv.n),
        z: pick(compared.z, nzcv.z),
        c: pick(compared.c, nzcv.c),
        v: pick(compared.v, nzcv.v),
        lt: pick(compared.lt, nzcv.n != nzcv.v),
    };
    env.write_flags(flags);
}

fn lift_axflag(env: &mut LiftEnv) {
    let f = env.read_flags();
    let z = env.ir.binop(BinOp::Or, IrType::I1, f.z, f.v);
    let nv = env.ir.not(IrType::I1, f.v);
    let c = env.ir.binop(BinOp::And, IrType::I1, f.c, nv);
    env.write_flags(Flags { n: false.into(), z, c, v: false.into(), lt: false.into() });
}

fn lift_xaflag(env: &mut LiftEnv) {
    let f = env.read_flags();
    let nc = env.ir.not(IrType::I1, f.c);
    let nz = env.ir.not(IrType::I1, f.z);
    let n = env.ir.binop(BinOp::And, IrType::I1, nc, nz);
    let z = env.ir.binop(BinOp::And, IrType::I1, f.z, f.c);
    let c = env.ir.binop(BinOp::Or, IrType::I1, f.c, f.z);
    let v = env.ir.binop(BinOp::And, IrType::I1, nc, f.z);
    let lt = env.ir.binop(BinOp::Xor, IrType::I1, n, v);
    env.write_flags(Flags { n, z, c, v, lt });
}
