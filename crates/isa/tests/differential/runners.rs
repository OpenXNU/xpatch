use crate::InstCase;
use arm64::{INSN_BYTES, PhysReg};
use core::fmt::Write as _;
use ir::ops::{BinOp, Cast};
use ir::{
    Flag, INTRINSIC_DECLS, IrBuilder, IrType, Label, LiftEnv, LiftError, Resolver, Slot, Val,
};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct CaseResolver {
    end_addr: u64,
}

impl Resolver for CaseResolver {
    fn pc_rel_addr(&mut self, _: &mut IrBuilder, target: u64) -> Result<Val, LiftError> {
        Err(LiftError::new(target, "pc-rel not used in unit cases"))
    }
    fn emit_jump(&mut self, env: &mut LiftEnv, target: u64) -> Result<(), LiftError> {
        if target <= self.end_addr && target.is_multiple_of(4) {
            env.ir.br(Label(target));
            Ok(())
        } else {
            Err(LiftError::new(env.addr, "jump outside case"))
        }
    }
    fn emit_cond_jump(
        &mut self,
        env: &mut LiftEnv,
        taken: Val,
        target: u64,
        fall: Label,
    ) -> Result<(), LiftError> {
        if target <= self.end_addr && target.is_multiple_of(4) {
            env.ir.br_cond(taken, Label(target), fall);
            Ok(())
        } else {
            Err(LiftError::new(env.addr, "cond jump outside case"))
        }
    }
    fn emit_call(&mut self, env: &mut LiftEnv, _: u64, _: bool) -> Result<(), LiftError> {
        Err(LiftError::new(env.addr, "calls not used in unit cases"))
    }
    fn emit_indirect(&mut self, env: &mut LiftEnv, _: Val, _: bool) -> Result<(), LiftError> {
        Err(LiftError::new(env.addr, "calls not used in unit cases"))
    }
    fn emit_ret(&mut self, env: &mut LiftEnv) {
        env.ir.br("bb_end");
    }
}

pub fn build_arm64_runner(tmp: &Path, cases: &[InstCase]) -> PathBuf {
    let mut s = String::from(
        ".text\n.globl _start\n_start:\nsub sp, sp, #224\n.Lloop:\nmov x19, #0\n.Lread:\n\
         mov x0, #0\nadd x1, sp, x19\nmov x2, #208\nsub x2, x2, x19\nmov x8, #63\nsvc #0\n\
         cbz x0, .Ldone\nadd x19, x19, x0\ncmp x19, #208\nb.lt .Lread\n\
         ldr x9, [sp]\nadrp x10, case_table\nadd x10, x10, :lo12:case_table\n\
         ldr x10, [x10, x9, lsl #3]\nadd x0, sp, #8\nblr x10\nmov x19, #0\n.Lwrite:\n\
         mov x0, #1\nadd x1, sp, #8\nadd x1, x1, x19\nmov x2, #200\nsub x2, x2, x19\n\
         mov x8, #64\nsvc #0\nadd x19, x19, x0\ncmp x19, #200\nb.lt .Lwrite\nb .Lloop\n\
         .Ldone:\nmov x0, #0\nmov x8, #94\nsvc #0\n",
    );
    for (i, tc) in cases.iter().enumerate() {
        let _ = writeln!(
            s,
            "case_{i}:\nstp x19, x30, [sp, #-16]!\nmov x19, x0\n\
             ldr x9, [x19, #128]\nmsr nzcv, x9\n\
             ldp x0, x1, [x19, #0]\nldp x2, x3, [x19, #16]\n\
             ldp x4, x5, [x19, #32]\nldp x6, x7, [x19, #48]\n\
             ldp q0, q1, [x19, #64]\nldp q2, q3, [x19, #96]\nadd x8, x19, #136"
        );
        for &w in &tc.words {
            let _ = writeln!(s, ".word {w:#010x}");
        }
        let _ = writeln!(
            s,
            "stp x0, x1, [x19, #0]\nstp x2, x3, [x19, #16]\n\
             stp x4, x5, [x19, #32]\nstp x6, x7, [x19, #48]\n\
             stp q0, q1, [x19, #64]\nstp q2, q3, [x19, #96]\n\
             mrs x9, nzcv\nand x9, x9, #0xf0000000\nstr x9, [x19, #128]\n\
             ldp x19, x30, [sp], #16\nret"
        );
    }
    s.push_str(".section .rodata\n.p2align 3\ncase_table:\n");
    for i in 0..cases.len() {
        let _ = writeln!(s, ".quad case_{i}");
    }
    let (asm, bin) = (tmp.join("arm.S"), tmp.join("arm_runner"));
    fs::write(&asm, s).unwrap();
    let st = Command::new("clang")
        .args(["-target", "aarch64-linux-gnu", "-nostdlib", "-static", "-fuse-ld=lld"])
        .args([asm.as_os_str(), "-o".as_ref(), bin.as_os_str()])
        .status()
        .unwrap();
    assert!(st.success(), "assemble aarch64 runner");
    bin
}

pub fn build_x64_runner(tmp: &Path, cases: &[InstCase]) -> PathBuf {
    let mut ir = IrBuilder::new();
    ir.raw_line(INTRINSIC_DECLS);
    for (i, tc) in cases.iter().enumerate() {
        for (name, whole_vectors) in [("case", false), ("whole", true)] {
            ir.whole_vectors = whole_vectors;
            emit_lifted_case(&mut ir, &format!("{name}_{i}"), tc);
        }
    }
    let (ll, drv, bin) = (tmp.join("cases.ll"), tmp.join("drv.c"), tmp.join("x64_runner"));
    fs::write(&ll, ir.finish()).unwrap();

    let mut c = String::from("#include <stdint.h>\n#include <stdio.h>\n#include <string.h>\n");
    for i in 0..cases.len() {
        let _ = writeln!(c, "void case_{i}(void *), whole_{i}(void *);");
    }
    c.push_str("typedef void (*fn_t)(void *);\nstatic fn_t tbl[][2] = {");
    for i in 0..cases.len() {
        let _ = write!(c, "{{case_{i}, whole_{i}}},");
    }
    c.push_str(
        "};\nint main(void) { _Alignas(16) uint8_t buf[208]; uint8_t in[208], out[208];\n\
         while (fread(buf, 1, 208, stdin) == 208) {\n\
           uint64_t idx = 0; for (int k = 7; k >= 0; k--) idx = (idx << 8) | buf[k];\n\
           memcpy(in, buf, 208); tbl[idx][0](buf + 8); memcpy(out, buf, 208);\n\
           memcpy(buf, in, 208); tbl[idx][1](buf + 8);\n\
           if (memcmp(out, buf, 208)) { fprintf(stderr, \"case %d\\n\", (int)idx); return 1; }\n\
           fwrite(buf + 8, 1, 200, stdout);\n\
         } return 0; }\n",
    );
    fs::write(&drv, c).unwrap();
    let st = Command::new("clang")
        .args(["-O2", "-Wno-override-module"])
        .args([drv.as_os_str(), ll.as_os_str(), "-lm".as_ref(), "-o".as_ref(), bin.as_os_str()])
        .status()
        .unwrap();
    assert!(st.success(), "compile lifted x64 runner");
    bin
}

fn emit_lifted_case(ir: &mut IrBuilder, function: &str, tc: &InstCase) {
    let decoded = tc.words.iter().filter_map(|&word| isa::decode(0, word).ok());
    let strict_fp = decoded.into_iter().any(isa::uses_fp_environment);
    let strict = if strict_fp { " strictfp" } else { "" };
    ir.strict_fp = strict_fp;
    ir.raw_line(&format!("define void @{function}(ptr %s){strict} {{"));
    ir.label("entry");
    emit_case_prologue(ir);
    ir.br(Label(0));

    let mut env = LiftEnv::new(core::mem::take(ir));
    let end_addr = (tc.words.len() as u64) * INSN_BYTES;
    let mut res = CaseResolver { end_addr };
    for (k, &word) in tc.words.iter().enumerate() {
        let addr = (k as u64) * INSN_BYTES;
        env.ir.label(Label(addr));
        env.addr = addr;
        env.terminated = false;
        let insn = isa::decode(addr, word).unwrap_or_else(|e| panic!("{}: {e}", tc.name));
        isa::lift(insn, &mut env, &mut res).unwrap_or_else(|e| panic!("{}: {e}", tc.name));
        if !env.terminated {
            env.ir.br(Label(addr + INSN_BYTES));
        }
    }
    env.ir.label(Label(end_addr));
    env.ir.br("bb_end");
    env.ir.label("bb_end");
    emit_case_epilogue(&mut env.ir);
    env.ir.emit_void(format_args!("ret void"));
    *ir = env.ir;
    ir.raw_line("}\n");
}

/// Offsets in the state that both runners read and write.
const GP_OFFSET: u64 = 0;
const VEC_OFFSET: u64 = 64;
const NZCV_OFFSET: u64 = 128;
const MEM_OFFSET: u64 = 136;
const NZCV_BITS: [(Flag, u8); 4] =
    [(Flag::Negative, 31), (Flag::Zero, 30), (Flag::Carry, 29), (Flag::Overflow, 28)];

fn emit_case_prologue(ir: &mut IrBuilder) {
    for (reg, off) in case_regs() {
        ir.alloca_slot(reg, Val::Zero);
        let ptr = ir.ptr_offset("%s", off);
        let val = load_unaligned(ir, Slot::from(reg).ty(), ptr);
        ir.store_slot(reg, val);
    }
    let mem = ir.ptr_offset("%s", MEM_OFFSET);
    ir.alloca_slot(MEM_REG, Val::Zero);
    let mem = ir.ptr_to_int(mem);
    ir.store_slot(MEM_REG, mem);

    let ptr = ir.ptr_offset("%s", NZCV_OFFSET);
    let nzcv = load_unaligned(ir, IrType::I64, ptr);
    for (flag, shift) in NZCV_BITS {
        let bit = ir.binop(BinOp::Lshr, IrType::I64, nzcv, shift);
        let bit = ir.cast(Cast::Trunc, IrType::I64, bit, IrType::I1);
        ir.alloca_slot(flag, bit);
    }
    let n = ir.load_slot(Flag::Negative);
    let v = ir.load_slot(Flag::Overflow);
    let less = ir.binop(BinOp::Xor, IrType::I1, n, v);
    ir.alloca_slot(Flag::Less, less);
}

fn emit_case_epilogue(ir: &mut IrBuilder) {
    for (reg, off) in case_regs() {
        let val = ir.load_slot(reg);
        let ptr = ir.ptr_offset("%s", off);
        let ty = Slot::from(reg).ty();
        ir.emit_void(format_args!("store {ty} {val}, ptr {ptr}, align 8"));
    }
    let mut nzcv = Val::Int(0);
    for (flag, shift) in NZCV_BITS {
        let bit = ir.load_slot(flag);
        let bit = ir.cast(Cast::Zext, IrType::I1, bit, IrType::I64);
        let bit = ir.binop(BinOp::Shl, IrType::I64, bit, shift);
        nzcv = ir.binop(BinOp::Or, IrType::I64, nzcv, bit);
    }
    let ptr = ir.ptr_offset("%s", NZCV_OFFSET);
    ir.emit_void(format_args!("store i64 {nzcv}, ptr {ptr}, align 8"));
}

const MEM_REG: PhysReg = PhysReg::Gp(8);

fn case_regs() -> impl Iterator<Item = (PhysReg, u64)> {
    let gp = (0..8).map(|n| (PhysReg::Gp(n), GP_OFFSET + u64::from(n) * 8));
    let vec = (0..4).map(|n| (PhysReg::Vec(n), VEC_OFFSET + u64::from(n) * 16));
    gp.chain(vec)
}

fn load_unaligned(ir: &mut IrBuilder, ty: IrType, ptr: Val) -> Val {
    ir.emit_val(format_args!("load {ty}, ptr {ptr}, align 8"))
}

pub fn run_arm64(bin: &Path, in_path: &Path) -> Vec<u8> {
    let qemu = std::env::var("QEMU_AARCH64").unwrap_or_else(|_| "qemu-aarch64".to_string());
    let mut cmd = Command::new(qemu);
    cmd.arg(bin);
    run_with_stdin(&mut cmd, in_path)
}

pub fn run_with_stdin(cmd: &mut Command, in_path: &Path) -> Vec<u8> {
    let stdin = File::open(in_path).expect("open inputs");
    let out = cmd
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn runner");
    assert!(out.status.success(), "runner failed: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}
