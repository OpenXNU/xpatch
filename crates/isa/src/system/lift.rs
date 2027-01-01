use super::{SysOp, UserSysReg};
use arm64::{Reg, Width};
use ir::ops::{BinOp, Cast};
use ir::{Flags, IrType, LiftEnv, LiftError, Val};

const DCZID_64_BYTES: u64 = 4;
const CTR_APPLE_M1: u64 = 0x8444_c004;
const COUNTER_HZ: u64 = 24_000_000;
const DC_ZVA_BYTES: i64 = 64;
const DC_ZVA_MASK: i64 = -DC_ZVA_BYTES;
const SYSCALL_ARGS: u32 = 8;
const DIT_BIT: i64 = 1 << 24;

pub fn lift(insn: SysOp, env: &mut LiftEnv) -> Result<(), LiftError> {
    match insn {
        SysOp::Mrs { reg, rt } => lift_mrs(env, reg, rt),
        SysOp::Msr { reg, rt } => lift_msr(env, reg, rt),
        SysOp::MsrDitImm { value } => {
            let bits = if value { DIT_BIT } else { 0 };
            let ptr = env
                .ir
                .emit_val(format_args!("call ptr @llvm.threadlocal.address.p0(ptr @__xpatch_dit)"));
            env.ir.emit_void(format_args!("store i64 {bits}, ptr {ptr}, align 8"));
        }
        SysOp::Svc => lift_svc(env),
        SysOp::DcZva { rt } => {
            let addr = env.read_gp(rt, Width::X64);
            let aligned = env.ir.binop(BinOp::And, IrType::I64, addr, DC_ZVA_MASK);
            let ptr = env.ir.int_to_ptr(aligned);
            env.ir.emit_void(format_args!(
                "call void @llvm.memset.p0.i64(ptr {ptr}, i8 0, i64 {DC_ZVA_BYTES}, i1 false)"
            ));
        }
    }
    Ok(())
}

/// The kernel sets the carry flag if a call fails.
fn lift_svc(env: &mut LiftEnv) {
    let number = env.read_gp(Reg::X16, Width::X64);
    let args: Vec<String> = (0..SYSCALL_ARGS)
        .map(|i| env.read_gp(Reg::from_bits(i), Width::X64))
        .map(|arg| format!("i64 {arg}"))
        .collect();
    let all = env.ir.emit_val(format_args!(
        "call {{ i64, i64, i1 }} @__xpatch_syscall(i64 {number}, {})",
        args.join(", ")
    ));
    let mut field =
        |i: u32| env.ir.emit_val(format_args!("extractvalue {{ i64, i64, i1 }} {all}, {i}"));
    let (first, second, c) = (field(0), field(1), field(2));
    env.write_gp(Reg::from_bits(0), Width::X64, first);
    env.write_gp(Reg::X1, Width::X64, second);
    let flags = env.read_flags();
    env.write_flags(Flags { c, ..flags });
}

fn lift_mrs(env: &mut LiftEnv, reg: UserSysReg, rt: Reg) {
    let val = match reg {
        UserSysReg::Nzcv => read_nzcv(env),
        UserSysReg::Dit => load_tls(env, "@__xpatch_dit"),
        UserSysReg::TpidrEl0 => env.ir.emit_val(format_args!("call i64 @__xpatch_cpu_number()")),
        UserSysReg::DczidEl0 => DCZID_64_BYTES.into(),
        UserSysReg::Tpidr2El0 => 0_u64.into(),
        UserSysReg::CtrEl0 => CTR_APPLE_M1.into(),
        UserSysReg::CntfrqEl0 => COUNTER_HZ.into(),
        UserSysReg::CntvctEl0 => env.ir.emit_val(format_args!("call i64 @__xpatch_counter()")),
        UserSysReg::Fpcr => env.ir.emit_val(format_args!("call i64 @__xpatch_read_fpcr()")),
        UserSysReg::Fpsr => env.ir.emit_val(format_args!("call i64 @__xpatch_read_fpsr()")),
        UserSysReg::TpidrroEl0 => env.ir.emit_val(format_args!("call i64 @__xpatch_thread_data()")),
    };
    env.write_gp(rt, Width::X64, val);
}

fn lift_msr(env: &mut LiftEnv, reg: UserSysReg, rt: Reg) {
    let raw = env.read_gp(rt, Width::X64);
    match reg {
        UserSysReg::Nzcv => write_nzcv(env, raw),
        UserSysReg::Dit => {
            let masked = env.ir.binop(BinOp::And, IrType::I64, raw, DIT_BIT);
            store_tls(env, "@__xpatch_dit", masked);
        }
        UserSysReg::Fpcr => {
            env.ir.emit_void(format_args!("call void @__xpatch_write_fpcr(i64 {raw})"));
        }
        UserSysReg::Fpsr => {
            env.ir.emit_void(format_args!("call void @__xpatch_write_fpsr(i64 {raw})"));
        }
        // The kernel replaces this number when it runs another thread.
        UserSysReg::TpidrEl0
        | UserSysReg::DczidEl0
        | UserSysReg::Tpidr2El0
        | UserSysReg::CtrEl0
        | UserSysReg::CntfrqEl0
        | UserSysReg::CntvctEl0
        | UserSysReg::TpidrroEl0 => {}
    }
}

fn read_nzcv(env: &mut LiftEnv) -> Val {
    let f = env.read_flags();
    let place = |env: &mut LiftEnv, flag: Val, shift: u32| {
        let ext = env.ir.cast(Cast::Zext, IrType::I1, flag, IrType::I64);
        env.ir.binop(BinOp::Shl, IrType::I64, ext, shift)
    };
    let n = place(env, f.n, 31);
    let z = place(env, f.z, 30);
    let c = place(env, f.c, 29);
    let v = place(env, f.v, 28);
    let nz = env.ir.binop(BinOp::Or, IrType::I64, n, z);
    let cv = env.ir.binop(BinOp::Or, IrType::I64, c, v);
    env.ir.binop(BinOp::Or, IrType::I64, nz, cv)
}

fn write_nzcv(env: &mut LiftEnv, raw: Val) {
    let extract = |env: &mut LiftEnv, shift: u32| {
        let sh = env.ir.binop(BinOp::Lshr, IrType::I64, raw, shift);
        env.ir.cast(Cast::Trunc, IrType::I64, sh, IrType::I1)
    };
    let n = extract(env, 31);
    let z = extract(env, 30);
    let c = extract(env, 29);
    let v = extract(env, 28);
    let lt = env.ir.binop(BinOp::Xor, IrType::I1, n, v);
    env.write_flags(Flags { n, z, c, v, lt });
}

fn load_tls(env: &mut LiftEnv, sym: &str) -> Val {
    let ptr = env.ir.emit_val(format_args!("call ptr @llvm.threadlocal.address.p0(ptr {sym})"));
    env.ir.emit_val(format_args!("load i64, ptr {ptr}, align 8"))
}

fn store_tls(env: &mut LiftEnv, sym: &str, val: Val) {
    let ptr = env.ir.emit_val(format_args!("call ptr @llvm.threadlocal.address.p0(ptr {sym})"));
    env.ir.emit_void(format_args!("store i64 {val}, ptr {ptr}, align 8"));
}
