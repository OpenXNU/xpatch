use super::CryptoOp;
use super::lift::{write_arranged, write_scalar_lane};
use arm64::{LaneSize, VecReg};
use ir::ops::{BinOp, Cast};
use ir::{IrType, LiftEnv, ScalarTy, Val};

const V16I8: IrType = IrType::Vec(16, ScalarTy::I8);
const V8I16: IrType = IrType::Vec(8, ScalarTy::I16);
const V4I32: IrType = IrType::Vec(4, ScalarTy::I32);
const V2I64: IrType = IrType::Vec(2, ScalarTy::I64);

pub(super) fn lift_crypto(
    env: &mut LiftEnv,
    op: CryptoOp,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
    va: VecReg,
    imm: u8,
) {
    match op {
        CryptoOp::Pmul { q } => lift_pmul(env, q, vd, vn, vm),
        CryptoOp::Pmull8 { high } => lift_pmull8(env, high, vd, vn, vm),
        CryptoOp::Pmull64 { high } => lift_pmull64(env, high, vd, vn, vm),
        CryptoOp::Aese | CryptoOp::Aesd | CryptoOp::Aesmc | CryptoOp::Aesimc => {
            lift_aes(env, op, vd, vn)
        }
        CryptoOp::Sha1c | CryptoOp::Sha1p | CryptoOp::Sha1m => lift_sha1_round(env, op, vd, vn, vm),
        CryptoOp::Sha1h => lift_sha1h(env, vd, vn),
        CryptoOp::Sha1su0 => lift_sha1su0(env, vd, vn, vm),
        CryptoOp::Sha1su1 => lift_sha1su1(env, vd, vn),
        CryptoOp::Sha256h | CryptoOp::Sha256h2 => {
            lift_sha256h(env, op == CryptoOp::Sha256h2, vd, vn, vm)
        }
        CryptoOp::Sha256su0 => lift_sha256su0(env, vd, vn),
        CryptoOp::Sha256su1 => lift_sha256su1(env, vd, vn, vm),
        CryptoOp::Sha512h | CryptoOp::Sha512h2 => {
            lift_sha512h(env, op == CryptoOp::Sha512h2, vd, vn, vm)
        }
        CryptoOp::Sha512su0 => lift_sha512su0(env, vd, vn),
        CryptoOp::Sha512su1 => lift_sha512su1(env, vd, vn, vm),
        CryptoOp::Eor3 | CryptoOp::Bcax | CryptoOp::Rax1 | CryptoOp::Xar => {
            lift_sha3(env, op, vd, vn, vm, va, imm)
        }
    }
}

fn lift_pmul(env: &mut LiftEnv, q: bool, vd: VecReg, vn: VecReg, vm: VecReg) {
    let a = env.read_vec(vn, V16I8);
    let b = env.read_vec(vm, V16I8);
    let count = if q { 16 } else { 8 };
    let mut out = Val::Zero;
    for i in 0..count {
        let ai = env.ir.extract_lane(V16I8, a, i);
        let bi = env.ir.extract_lane(V16I8, b, i);
        let prod = env.ir.emit_val(format_args!("call i16 @__xpatch_pmull8(i8 {ai}, i8 {bi})"));
        let lo = env.ir.cast(Cast::Trunc, IrType::I16, prod, IrType::I8);
        out = env.ir.insert_lane(V16I8, out, lo, i);
    }
    write_arranged(env, vd, V16I8, out, q);
}

fn lift_pmull8(env: &mut LiftEnv, high: bool, vd: VecReg, vn: VecReg, vm: VecReg) {
    let a = env.read_vec(vn, V16I8);
    let b = env.read_vec(vm, V16I8);
    let base = if high { 8 } else { 0 };
    let mut out = Val::Zero;
    for i in 0..8 {
        let ai = env.ir.extract_lane(V16I8, a, base + i);
        let bi = env.ir.extract_lane(V16I8, b, base + i);
        let prod = env.ir.emit_val(format_args!("call i16 @__xpatch_pmull8(i8 {ai}, i8 {bi})"));
        out = env.ir.insert_lane(V8I16, out, prod, i);
    }
    write_arranged(env, vd, V8I16, out, true);
}

fn lift_pmull64(env: &mut LiftEnv, high: bool, vd: VecReg, vn: VecReg, vm: VecReg) {
    let a = env.read_vec(vn, V2I64);
    let b = env.read_vec(vm, V2I64);
    let idx = u8::from(high);
    let ai = env.ir.extract_lane(V2I64, a, idx);
    let bi = env.ir.extract_lane(V2I64, b, idx);
    let prod = env.ir.emit_val(format_args!("call i128 @__xpatch_pmull64(i64 {ai}, i64 {bi})"));
    let vec = env.ir.cast(Cast::Bitcast, IrType::I128, prod, IrType::V128);
    env.write_vec(vd, IrType::V128, vec);
}

fn lift_aes(env: &mut LiftEnv, op: CryptoOp, vd: VecReg, vn: VecReg) {
    let n = env.read_vec(vn, V16I8);
    let res = match op {
        CryptoOp::Aese => {
            let d = env.read_vec(vd, V16I8);
            env.ir.emit_val(format_args!(
                "call <16 x i8> @__xpatch_aese(<16 x i8> {d}, <16 x i8> {n})"
            ))
        }
        CryptoOp::Aesd => {
            let d = env.read_vec(vd, V16I8);
            env.ir.emit_val(format_args!(
                "call <16 x i8> @__xpatch_aesd(<16 x i8> {d}, <16 x i8> {n})"
            ))
        }
        CryptoOp::Aesmc => {
            env.ir.emit_val(format_args!("call <16 x i8> @__xpatch_aesmc(<16 x i8> {n})"))
        }
        _ => env.ir.emit_val(format_args!("call <16 x i8> @__xpatch_aesimc(<16 x i8> {n})")),
    };
    write_arranged(env, vd, V16I8, res, true);
}

fn lift_sha1_round(env: &mut LiftEnv, op: CryptoOp, vd: VecReg, vn: VecReg, vm: VecReg) {
    let d = env.read_vec(vd, V4I32);
    let n = env.read_vec(vn, V4I32);
    let e = env.ir.extract_lane(V4I32, n, 0);
    let m = env.read_vec(vm, V4I32);
    let mode = match op {
        CryptoOp::Sha1c => 0,
        CryptoOp::Sha1p => 1,
        _ => 2,
    };
    let res = env.ir.emit_val(format_args!(
        "call <4 x i32> @__xpatch_sha1_round(<4 x i32> {d}, i32 {e}, <4 x i32> {m}, i32 {mode})"
    ));
    write_arranged(env, vd, V4I32, res, true);
}

fn lift_sha1h(env: &mut LiftEnv, vd: VecReg, vn: VecReg) {
    let n = env.read_vec(vn, V4I32);
    let e = env.ir.extract_lane(V4I32, n, 0);
    let rot = env.ir.emit_val(format_args!("call i32 @llvm.fshr.i32(i32 {e}, i32 {e}, i32 2)"));
    write_scalar_lane(env, vd, LaneSize::S32, rot);
}

fn lift_sha1su0(env: &mut LiftEnv, vd: VecReg, vn: VecReg, vm: VecReg) {
    let d = env.read_vec(vd, V4I32);
    let n = env.read_vec(vn, V4I32);
    let m = env.read_vec(vm, V4I32);
    let mid = env.ir.shuffle(V4I32, d, n, &[2, 3, 4, 5]);
    let x0 = env.ir.binop(BinOp::Xor, V4I32, d, mid);
    let res = env.ir.binop(BinOp::Xor, V4I32, x0, m);
    write_arranged(env, vd, V4I32, res, true);
}

fn lift_sha1su1(env: &mut LiftEnv, vd: VecReg, vn: VecReg) {
    let d = env.read_vec(vd, V4I32);
    let n = env.read_vec(vn, V4I32);
    let mut t = Val::Zero;
    for i in 0..3 {
        let ni = env.ir.extract_lane(V4I32, n, i + 1);
        t = env.ir.insert_lane(V4I32, t, ni, i);
    }
    let x = env.ir.binop(BinOp::Xor, V4I32, d, t);
    let mut rot = Val::Zero;
    let mut r0 = Val::Zero;
    for i in 0..4 {
        let xi = env.ir.extract_lane(V4I32, x, i);
        let ri =
            env.ir.emit_val(format_args!("call i32 @llvm.fshr.i32(i32 {xi}, i32 {xi}, i32 31)"));
        if i == 0 {
            r0 = ri;
        }
        if i == 3 {
            let r0_rot = env
                .ir
                .emit_val(format_args!("call i32 @llvm.fshr.i32(i32 {r0}, i32 {r0}, i32 31)"));
            let r3 = env.ir.binop(BinOp::Xor, IrType::I32, ri, r0_rot);
            rot = env.ir.insert_lane(V4I32, rot, r3, 3);
        } else {
            rot = env.ir.insert_lane(V4I32, rot, ri, i);
        }
    }
    write_arranged(env, vd, V4I32, rot, true);
}

fn lift_sha256h(env: &mut LiftEnv, h2: bool, vd: VecReg, vn: VecReg, vm: VecReg) {
    let d = env.read_vec(vd, V4I32);
    let n = env.read_vec(vn, V4I32);
    let m = env.read_vec(vm, V4I32);
    let (x, y, flag) = if h2 { (n, d, "true") } else { (d, n, "false") };
    let res = env.ir.emit_val(format_args!(
        "call <4 x i32> @__xpatch_sha256h(<4 x i32> {x}, <4 x i32> {y}, <4 x i32> {m}, i1 {flag})"
    ));
    write_arranged(env, vd, V4I32, res, true);
}

fn lift_sha256su0(env: &mut LiftEnv, vd: VecReg, vn: VecReg) {
    let d = env.read_vec(vd, V4I32);
    let n = env.read_vec(vn, V4I32);
    let shifted = env.ir.shuffle(V4I32, d, n, &[1, 2, 3, 4]);
    let mut out = Val::Zero;
    for i in 0..4 {
        let di = env.ir.extract_lane(V4I32, d, i);
        let si = env.ir.extract_lane(V4I32, shifted, i);
        let s0 = env.ir.emit_val(format_args!("call i32 @__xpatch_sha256_sig0(i32 {si})"));
        let sum = env.ir.binop(BinOp::Add, IrType::I32, di, s0);
        out = env.ir.insert_lane(V4I32, out, sum, i);
    }
    write_arranged(env, vd, V4I32, out, true);
}

fn lift_sha256su1(env: &mut LiftEnv, vd: VecReg, vn: VecReg, vm: VecReg) {
    let d = env.read_vec(vd, V4I32);
    let n = env.read_vec(vn, V4I32);
    let m = env.read_vec(vm, V4I32);
    let t0 = env.ir.shuffle(V4I32, n, m, &[1, 2, 3, 4]);
    let base = env.ir.binop(BinOp::Add, V4I32, d, t0);
    let m2 = env.ir.extract_lane(V4I32, m, 2);
    let m3 = env.ir.extract_lane(V4I32, m, 3);
    let s1_0 = env.ir.emit_val(format_args!("call i32 @__xpatch_sha256_sig1(i32 {m2})"));
    let s1_1 = env.ir.emit_val(format_args!("call i32 @__xpatch_sha256_sig1(i32 {m3})"));
    let b0 = env.ir.extract_lane(V4I32, base, 0);
    let b1 = env.ir.extract_lane(V4I32, base, 1);
    let b2 = env.ir.extract_lane(V4I32, base, 2);
    let b3 = env.ir.extract_lane(V4I32, base, 3);
    let r0 = env.ir.binop(BinOp::Add, IrType::I32, b0, s1_0);
    let r1 = env.ir.binop(BinOp::Add, IrType::I32, b1, s1_1);
    let s1_2 = env.ir.emit_val(format_args!("call i32 @__xpatch_sha256_sig1(i32 {r0})"));
    let s1_3 = env.ir.emit_val(format_args!("call i32 @__xpatch_sha256_sig1(i32 {r1})"));
    let r2 = env.ir.binop(BinOp::Add, IrType::I32, b2, s1_2);
    let r3 = env.ir.binop(BinOp::Add, IrType::I32, b3, s1_3);
    let o0 = env.ir.insert_lane(V4I32, Val::Zero, r0, 0);
    let o1 = env.ir.insert_lane(V4I32, o0, r1, 1);
    let o2 = env.ir.insert_lane(V4I32, o1, r2, 2);
    let o3 = env.ir.insert_lane(V4I32, o2, r3, 3);
    write_arranged(env, vd, V4I32, o3, true);
}

fn lift_sha512h(env: &mut LiftEnv, h2: bool, vd: VecReg, vn: VecReg, vm: VecReg) {
    let d = env.read_vec(vd, V2I64);
    let n = env.read_vec(vn, V2I64);
    let m = env.read_vec(vm, V2I64);
    let helper = if h2 { "@__xpatch_sha512h2" } else { "@__xpatch_sha512h" };
    let res = env.ir.emit_val(format_args!(
        "call <2 x i64> {helper}(<2 x i64> {d}, <2 x i64> {n}, <2 x i64> {m})"
    ));
    write_arranged(env, vd, V2I64, res, true);
}

fn lift_sha512su0(env: &mut LiftEnv, vd: VecReg, vn: VecReg) {
    let d = env.read_vec(vd, V2I64);
    let n = env.read_vec(vn, V2I64);
    let d0 = env.ir.extract_lane(V2I64, d, 0);
    let d1 = env.ir.extract_lane(V2I64, d, 1);
    let n0 = env.ir.extract_lane(V2I64, n, 0);
    let s0 = env.ir.emit_val(format_args!("call i64 @__xpatch_sha512_sig0(i64 {d1})"));
    let s1 = env.ir.emit_val(format_args!("call i64 @__xpatch_sha512_sig0(i64 {n0})"));
    let r0 = env.ir.binop(BinOp::Add, IrType::I64, d0, s0);
    let r1 = env.ir.binop(BinOp::Add, IrType::I64, d1, s1);
    let o0 = env.ir.insert_lane(V2I64, Val::Zero, r0, 0);
    let o1 = env.ir.insert_lane(V2I64, o0, r1, 1);
    write_arranged(env, vd, V2I64, o1, true);
}

fn lift_sha512su1(env: &mut LiftEnv, vd: VecReg, vn: VecReg, vm: VecReg) {
    let d = env.read_vec(vd, V2I64);
    let n = env.read_vec(vn, V2I64);
    let m = env.read_vec(vm, V2I64);
    let mut out = Val::Zero;
    for i in 0..2 {
        let di = env.ir.extract_lane(V2I64, d, i);
        let ni = env.ir.extract_lane(V2I64, n, i);
        let mi = env.ir.extract_lane(V2I64, m, i);
        let s1 = env.ir.emit_val(format_args!("call i64 @__xpatch_sha512_sig1(i64 {ni})"));
        let t = env.ir.binop(BinOp::Add, IrType::I64, di, mi);
        let ri = env.ir.binop(BinOp::Add, IrType::I64, t, s1);
        out = env.ir.insert_lane(V2I64, out, ri, i);
    }
    write_arranged(env, vd, V2I64, out, true);
}

fn lift_sha3(
    env: &mut LiftEnv,
    op: CryptoOp,
    vd: VecReg,
    vn: VecReg,
    vm: VecReg,
    va: VecReg,
    imm: u8,
) {
    let n = env.read_vec(vn, V2I64);
    let m = env.read_vec(vm, V2I64);
    let res = match op {
        CryptoOp::Eor3 => {
            let a = env.read_vec(va, V2I64);
            let t = env.ir.binop(BinOp::Xor, V2I64, n, m);
            env.ir.binop(BinOp::Xor, V2I64, t, a)
        }
        CryptoOp::Bcax => {
            let a = env.read_vec(va, V2I64);
            let na = env.ir.not(V2I64, a);
            let t = env.ir.binop(BinOp::And, V2I64, m, na);
            env.ir.binop(BinOp::Xor, V2I64, n, t)
        }
        CryptoOp::Rax1 => {
            let mut out = Val::Zero;
            for i in 0..2 {
                let ni = env.ir.extract_lane(V2I64, n, i);
                let mi = env.ir.extract_lane(V2I64, m, i);
                let rot = env
                    .ir
                    .emit_val(format_args!("call i64 @llvm.fshr.i64(i64 {mi}, i64 {mi}, i64 63)"));
                let ri = env.ir.binop(BinOp::Xor, IrType::I64, ni, rot);
                out = env.ir.insert_lane(V2I64, out, ri, i);
            }
            out
        }
        _ => {
            let x = env.ir.binop(BinOp::Xor, V2I64, n, m);
            let mut out = Val::Zero;
            for i in 0..2 {
                let xi = env.ir.extract_lane(V2I64, x, i);
                let ri = env.ir.emit_val(format_args!(
                    "call i64 @llvm.fshr.i64(i64 {xi}, i64 {xi}, i64 {imm})"
                ));
                out = env.ir.insert_lane(V2I64, out, ri, i);
            }
            out
        }
    };
    write_arranged(env, vd, V2I64, res, true);
}
