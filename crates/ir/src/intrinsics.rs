/// Functions of macOS that are declared in `INTRINSIC_DECLS`.
pub const DECLARED_FUNCTIONS: [&str; 1] = ["mach_absolute_time"];

pub const INTRINSIC_DECLS: &str = concat!(
    "\
declare { i32, i1 } @llvm.uadd.with.overflow.i32(i32, i32)
declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64, i64)
declare { i32, i1 } @llvm.sadd.with.overflow.i32(i32, i32)
declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64, i64)
declare { i32, i1 } @llvm.ssub.with.overflow.i32(i32, i32)
declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64, i64)
declare i32 @llvm.fshr.i32(i32, i32, i32)
declare i64 @llvm.fshr.i64(i64, i64, i64)
declare i32 @llvm.bitreverse.i32(i32)
declare i64 @llvm.bitreverse.i64(i64)
declare i32 @llvm.bswap.i32(i32)
declare i64 @llvm.bswap.i64(i64)
declare i32 @llvm.ctlz.i32(i32, i1)
declare i64 @llvm.ctlz.i64(i64, i1)
declare i16 @llvm.fptosi.sat.i16.f16(half)
declare i16 @llvm.fptoui.sat.i16.f16(half)
declare i32 @llvm.fptosi.sat.i32.f16(half)
declare i32 @llvm.fptosi.sat.i32.f32(float)
declare i32 @llvm.fptosi.sat.i32.f64(double)
declare i64 @llvm.fptosi.sat.i64.f16(half)
declare i64 @llvm.fptosi.sat.i64.f32(float)
declare i64 @llvm.fptosi.sat.i64.f64(double)
declare i32 @llvm.fptoui.sat.i32.f16(half)
declare i32 @llvm.fptoui.sat.i32.f32(float)
declare i32 @llvm.fptoui.sat.i32.f64(double)
declare i64 @llvm.fptoui.sat.i64.f16(half)
declare i64 @llvm.fptoui.sat.i64.f32(float)
declare i64 @llvm.fptoui.sat.i64.f64(double)
declare <4 x i32> @llvm.fptosi.sat.v4i32.v4f32(<4 x float>)
declare <4 x i32> @llvm.fptoui.sat.v4i32.v4f32(<4 x float>)
declare <2 x i64> @llvm.fptosi.sat.v2i64.v2f64(<2 x double>)
declare <2 x i64> @llvm.fptoui.sat.v2i64.v2f64(<2 x double>)
declare float @llvm.fma.f32(float, float, float)
declare double @llvm.fma.f64(double, double, double)
declare half @llvm.sqrt.f16(half)
declare float @llvm.sqrt.f32(float)
declare double @llvm.sqrt.f64(double)
declare <4 x float> @llvm.sqrt.v4f32(<4 x float>)
declare <2 x double> @llvm.sqrt.v2f64(<2 x double>)
declare <4 x i32> @llvm.x86.sse2.cvttps2dq(<4 x float>)
declare half @llvm.roundeven.f16(half)
declare float @llvm.roundeven.f32(float)
declare double @llvm.roundeven.f64(double)
declare <4 x float> @llvm.roundeven.v4f32(<4 x float>)
declare <2 x double> @llvm.roundeven.v2f64(<2 x double>)
declare half @llvm.round.f16(half)
declare float @llvm.round.f32(float)
declare double @llvm.round.f64(double)
declare <4 x float> @llvm.round.v4f32(<4 x float>)
declare <2 x double> @llvm.round.v2f64(<2 x double>)
declare half @llvm.ceil.f16(half)
declare float @llvm.ceil.f32(float)
declare double @llvm.ceil.f64(double)
declare <4 x float> @llvm.ceil.v4f32(<4 x float>)
declare <2 x double> @llvm.ceil.v2f64(<2 x double>)
declare half @llvm.floor.f16(half)
declare float @llvm.floor.f32(float)
declare double @llvm.floor.f64(double)
declare <4 x float> @llvm.floor.v4f32(<4 x float>)
declare <2 x double> @llvm.floor.v2f64(<2 x double>)
declare half @llvm.trunc.f16(half)
declare float @llvm.trunc.f32(float)
declare double @llvm.trunc.f64(double)
declare <4 x float> @llvm.trunc.v4f32(<4 x float>)
declare <2 x double> @llvm.trunc.v2f64(<2 x double>)
declare half @llvm.maximum.f16(half, half)
declare float @llvm.maximum.f32(float, float)
declare double @llvm.maximum.f64(double, double)
declare half @llvm.minimum.f16(half, half)
declare float @llvm.minimum.f32(float, float)
declare double @llvm.minimum.f64(double, double)
declare i32 @llvm.ctpop.i32(i32)
declare i64 @llvm.ctpop.i64(i64)
declare i32 @llvm.cttz.i32(i32, i1)
declare i64 @llvm.cttz.i64(i64, i1)
declare <16 x i8> @llvm.ctpop.v16i8(<16 x i8>)
declare <16 x i8> @llvm.bitreverse.v16i8(<16 x i8>)
declare <16 x i8> @llvm.ctlz.v16i8(<16 x i8>, i1)
declare <8 x i16> @llvm.ctlz.v8i16(<8 x i16>, i1)
declare <4 x i32> @llvm.ctlz.v4i32(<4 x i32>, i1)
declare <16 x i8> @llvm.sadd.sat.v16i8(<16 x i8>, <16 x i8>)
declare <8 x i16> @llvm.sadd.sat.v8i16(<8 x i16>, <8 x i16>)
declare <4 x i32> @llvm.sadd.sat.v4i32(<4 x i32>, <4 x i32>)
declare i8 @llvm.vector.reduce.add.v8i8(<8 x i8>)
declare i8 @llvm.vector.reduce.add.v16i8(<16 x i8>)
declare i16 @llvm.vector.reduce.add.v4i16(<4 x i16>)
declare i16 @llvm.vector.reduce.add.v8i16(<8 x i16>)
declare i16 @llvm.vector.reduce.add.v16i16(<16 x i16>)
declare i32 @llvm.vector.reduce.add.v4i32(<4 x i32>)
declare i32 @llvm.vector.reduce.add.v8i32(<8 x i32>)
declare i64 @llvm.vector.reduce.add.v2i64(<2 x i64>)
declare i64 @llvm.vector.reduce.add.v4i64(<4 x i64>)
declare i8 @llvm.vector.reduce.smax.v8i8(<8 x i8>)
declare i8 @llvm.vector.reduce.smax.v16i8(<16 x i8>)
declare i16 @llvm.vector.reduce.smax.v4i16(<4 x i16>)
declare i16 @llvm.vector.reduce.smax.v8i16(<8 x i16>)
declare i32 @llvm.vector.reduce.smax.v4i32(<4 x i32>)
declare i8 @llvm.vector.reduce.smin.v8i8(<8 x i8>)
declare i8 @llvm.vector.reduce.smin.v16i8(<16 x i8>)
declare i16 @llvm.vector.reduce.smin.v4i16(<4 x i16>)
declare i16 @llvm.vector.reduce.smin.v8i16(<8 x i16>)
declare i32 @llvm.vector.reduce.smin.v4i32(<4 x i32>)
declare i8 @llvm.vector.reduce.umax.v8i8(<8 x i8>)
declare i8 @llvm.vector.reduce.umax.v16i8(<16 x i8>)
declare i16 @llvm.vector.reduce.umax.v4i16(<4 x i16>)
declare i16 @llvm.vector.reduce.umax.v8i16(<8 x i16>)
declare i32 @llvm.vector.reduce.umax.v4i32(<4 x i32>)
declare i8 @llvm.vector.reduce.umin.v8i8(<8 x i8>)
declare i8 @llvm.vector.reduce.umin.v16i8(<16 x i8>)
declare i16 @llvm.vector.reduce.umin.v4i16(<4 x i16>)
declare i16 @llvm.vector.reduce.umin.v8i16(<8 x i16>)
declare i32 @llvm.vector.reduce.umin.v4i32(<4 x i32>)
declare <2 x i64> @llvm.sadd.sat.v2i64(<2 x i64>, <2 x i64>)
declare <16 x i8> @llvm.uadd.sat.v16i8(<16 x i8>, <16 x i8>)
declare <8 x i16> @llvm.uadd.sat.v8i16(<8 x i16>, <8 x i16>)
declare <4 x i32> @llvm.uadd.sat.v4i32(<4 x i32>, <4 x i32>)
declare <2 x i64> @llvm.uadd.sat.v2i64(<2 x i64>, <2 x i64>)
declare <16 x i8> @llvm.ssub.sat.v16i8(<16 x i8>, <16 x i8>)
declare <8 x i16> @llvm.ssub.sat.v8i16(<8 x i16>, <8 x i16>)
declare <4 x i32> @llvm.ssub.sat.v4i32(<4 x i32>, <4 x i32>)
declare <2 x i64> @llvm.ssub.sat.v2i64(<2 x i64>, <2 x i64>)
declare <16 x i8> @llvm.usub.sat.v16i8(<16 x i8>, <16 x i8>)
declare <8 x i16> @llvm.usub.sat.v8i16(<8 x i16>, <8 x i16>)
declare <4 x i32> @llvm.usub.sat.v4i32(<4 x i32>, <4 x i32>)
declare <2 x i64> @llvm.usub.sat.v2i64(<2 x i64>, <2 x i64>)
declare i32 @llvm.eh.typeid.for.p0(ptr)
declare ptr @llvm.threadlocal.address.p0(ptr)
declare ptr @llvm.returnaddress(i32)
declare ptr @llvm.frameaddress.p0(i32)
declare void @llvm.memset.p0.i64(ptr nocapture writeonly, i8, i64, i1 immarg)
declare void @llvm.trap()
declare void @llvm.stackrestore.p0(ptr)
declare <16 x i8> @llvm.x86.ssse3.pshuf.b.128(<16 x i8>, <16 x i8>)

define internal <16 x i8> @__xpatch_pshufb(<16 x i8> %t, <16 x i8> %c) \"target-features\"=\"+ssse3\" {
  %r = call <16 x i8> @llvm.x86.ssse3.pshuf.b.128(<16 x i8> %t, <16 x i8> %c)
  ret <16 x i8> %r
}

@__xpatch_dit = internal thread_local global i64 0
@__xpatch_excl_valid = internal thread_local global i8 0
@__xpatch_excl_addr = internal thread_local global i64 0
@__xpatch_excl_lo = internal thread_local global i64 0
@__xpatch_excl_hi = internal thread_local global i64 0

; The counter of all Macs with an M1 to M4 runs at 24 MHz, mach_absolute_time counts nanoseconds.
declare i64 @mach_absolute_time()
define internal i64 @__xpatch_counter() {
  %ns = call i64 @mach_absolute_time()
  %scaled = mul i64 %ns, 3
  %ticks = udiv i64 %scaled, 125
  ret i64 %ticks
}

; The kernel of macOS stores the number of the processor in TPIDR_EL0 on arm64, and in the limit of
; the interrupt table on x86_64 (_os_cpu_number in os/tsd.h of XNU).
define internal i64 @__xpatch_cpu_number() {
  %table = alloca [16 x i8], align 8
  call void asm sideeffect \"sidt $0\", \"=*m\"(ptr elementtype([16 x i8]) %table)
  %limit = load i64, ptr %table, align 8
  %number = and i64 %limit, 4095
  ret i64 %number
}

; The first slot of the thread-specific data has the address of the pthread structure, which
; contains the slots at offset 224 (libpthread, _PTHREAD_STRUCT_DIRECT_TSD_OFFSET).
define internal i64 @__xpatch_thread_data() {
  %pthread = load i64, ptr addrspace(256) null, align 8
  %slots = add i64 %pthread, 224
  ret i64 %slots
}

; BSD calls have the same numbers on both architectures, and Mach calls have negative ones on arm64
; (xnu, osfmk/mach/i386/syscall_sw.h). The kernel reads the last two arguments after a return
; address on the stack. Calls that depend on the CPU start at 0x80000000 and are not supported.
define internal { i64, i64, i1 } @__xpatch_syscall(i64 %number, i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i64 %f, i64 %g, i64 %h) noinline {
  %n = trunc i64 %number to i32
  %is_mach = icmp slt i32 %n, 0
  %is_special = icmp eq i32 %n, -2147483648
  br i1 %is_special, label %special, label %start
special:
  call void @llvm.trap()
  unreachable
start:
  %positive = sub i32 0, %n
  %mach = or i32 %positive, 16777216
  %unix = or i32 %n, 33554432
  %code = select i1 %is_mach, i32 %mach, i32 %unix
  %rax = zext i32 %code to i64
  %all = call { i64, i64, i64, i64, i64, i64, i64, i64 } asm sideeffect \"leaq -128(%rsp), %rsp\\0Apushq $16\\0Apushq $15\\0Apushq $$0\\0Asyscall\\0Aleaq 152(%rsp), %rsp\\0Asetc %cl\", \"={rax},={rdx},={rcx},={rdi},={rsi},={r10},={r8},={r9},0,3,4,1,5,6,7,r,r,~{r11},~{memory},~{cc}\"(i64 %rax, i64 %a, i64 %b, i64 %c, i64 %d, i64 %e, i64 %f, i64 %g, i64 %h)
  %first = extractvalue { i64, i64, i64, i64, i64, i64, i64, i64 } %all, 0
  %rdx = extractvalue { i64, i64, i64, i64, i64, i64, i64, i64 } %all, 1
  %rcx = extractvalue { i64, i64, i64, i64, i64, i64, i64, i64 } %all, 2
  %carry = trunc i64 %rcx to i1
  %failed = select i1 %is_mach, i1 false, i1 %carry
  %result = select i1 %failed, i64 0, i64 %rdx
  %second = select i1 %is_mach, i64 %b, i64 %result
  %r0 = insertvalue { i64, i64, i1 } undef, i64 %first, 0
  %r1 = insertvalue { i64, i64, i1 } %r0, i64 %second, 1
  %r2 = insertvalue { i64, i64, i1 } %r1, i1 %failed, 2
  ret { i64, i64, i1 } %r2
}

define internal { i128, i1 } @__xpatch_cmpxchg128(ptr %p, i128 %c, i128 %n) noinline \"target-features\"=\"+cx16\" {
  %r = cmpxchg volatile ptr %p, i128 %c, i128 %n seq_cst seq_cst, align 16
  ret { i128, i1 } %r
}

define internal i128 @__xpatch_load128(ptr %p) noinline \"target-features\"=\"+cx16\" {
  %r = cmpxchg volatile ptr %p, i128 0, i128 0 seq_cst seq_cst, align 16
  %v = extractvalue { i128, i1 } %r, 0
  ret i128 %v
}

define internal void @__xpatch_clrex() {
  store i8 0, ptr @__xpatch_excl_valid, align 1
  ret void
}

define internal void @__xpatch_excl_mark(ptr %p, i64 %lo, i64 %hi) {
  %a = ptrtoint ptr %p to i64
  store i64 %a, ptr @__xpatch_excl_addr, align 8
  store i64 %lo, ptr @__xpatch_excl_lo, align 8
  store i64 %hi, ptr @__xpatch_excl_hi, align 8
  store i8 1, ptr @__xpatch_excl_valid, align 1
  ret void
}

define internal i1 @__xpatch_excl_take(ptr %p) {
  %v = load i8, ptr @__xpatch_excl_valid, align 1
  store i8 0, ptr @__xpatch_excl_valid, align 1
  %a = load i64, ptr @__xpatch_excl_addr, align 8
  %cur = ptrtoint ptr %p to i64
  %vok = icmp ne i8 %v, 0
  %aok = icmp eq i64 %a, %cur
  %ok = and i1 %vok, %aok
  ret i1 %ok
}

define internal i32 @__xpatch_stxr8(ptr %p, i8 %val) {
  %ok = call i1 @__xpatch_excl_take(ptr %p)
  br i1 %ok, label %cas, label %fail
cas:
  %lo = load i64, ptr @__xpatch_excl_lo, align 8
  %exp = trunc i64 %lo to i8
  %r = cmpxchg volatile ptr %p, i8 %exp, i8 %val seq_cst seq_cst, align 1
  %s = extractvalue { i8, i1 } %r, 1
  %st = select i1 %s, i32 0, i32 1
  ret i32 %st
fail:
  ret i32 1
}

define internal i32 @__xpatch_stxr16(ptr %p, i16 %val) {
  %ok = call i1 @__xpatch_excl_take(ptr %p)
  br i1 %ok, label %cas, label %fail
cas:
  %lo = load i64, ptr @__xpatch_excl_lo, align 8
  %exp = trunc i64 %lo to i16
  %r = cmpxchg volatile ptr %p, i16 %exp, i16 %val seq_cst seq_cst, align 2
  %s = extractvalue { i16, i1 } %r, 1
  %st = select i1 %s, i32 0, i32 1
  ret i32 %st
fail:
  ret i32 1
}

define internal i32 @__xpatch_stxr32(ptr %p, i32 %val) {
  %ok = call i1 @__xpatch_excl_take(ptr %p)
  br i1 %ok, label %cas, label %fail
cas:
  %lo = load i64, ptr @__xpatch_excl_lo, align 8
  %exp = trunc i64 %lo to i32
  %r = cmpxchg volatile ptr %p, i32 %exp, i32 %val seq_cst seq_cst, align 4
  %s = extractvalue { i32, i1 } %r, 1
  %st = select i1 %s, i32 0, i32 1
  ret i32 %st
fail:
  ret i32 1
}

define internal i32 @__xpatch_stxr64(ptr %p, i64 %val) {
  %ok = call i1 @__xpatch_excl_take(ptr %p)
  br i1 %ok, label %cas, label %fail
cas:
  %exp = load i64, ptr @__xpatch_excl_lo, align 8
  %r = cmpxchg volatile ptr %p, i64 %exp, i64 %val seq_cst seq_cst, align 8
  %s = extractvalue { i64, i1 } %r, 1
  %st = select i1 %s, i32 0, i32 1
  ret i32 %st
fail:
  ret i32 1
}

define internal i32 @__xpatch_stxp64(ptr %p, i128 %val) {
  %ok = call i1 @__xpatch_excl_take(ptr %p)
  br i1 %ok, label %cas, label %fail
cas:
  %lo = load i64, ptr @__xpatch_excl_lo, align 8
  %hi = load i64, ptr @__xpatch_excl_hi, align 8
  %elo = zext i64 %lo to i128
  %ehi = zext i64 %hi to i128
  %shi = shl i128 %ehi, 64
  %exp = or i128 %elo, %shi
  %r = call { i128, i1 } @__xpatch_cmpxchg128(ptr %p, i128 %exp, i128 %val)
  %s = extractvalue { i128, i1 } %r, 1
  %st = select i1 %s, i32 0, i32 1
  ret i32 %st
fail:
  ret i32 1
}
",
    include_str!("fp_helpers.ll"),
    include_str!("fp_environment.ll"),
    include_str!("bf16_helpers.ll"),
    include_str!("crypto_helpers.ll")
);
