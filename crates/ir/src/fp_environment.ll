; Bits 22 and 23 of fpcr are bits 14 and 13 of mxcsr. Bit 24 flushes inputs and results, which are
; bits 6 and 15 of mxcsr. The other bits are only kept.
@__xpatch_fpcr = internal thread_local global i64 0

define internal i32 @__xpatch_read_mxcsr() {
  %p = alloca i32, align 4
  call void @llvm.x86.sse.stmxcsr(ptr %p)
  %v = load i32, ptr %p, align 4
  ret i32 %v
}

define internal void @__xpatch_write_mxcsr(i32 %v) {
  %p = alloca i32, align 4
  store i32 %v, ptr %p, align 4
  call void @llvm.x86.sse.ldmxcsr(ptr %p)
  ret void
}

define internal i64 @__xpatch_read_fpcr() {
  %mxcsr = call i32 @__xpatch_read_mxcsr()
  %m = zext i32 %mxcsr to i64
  %up = and i64 %m, 16384
  %up_bit = shl i64 %up, 8
  %down = and i64 %m, 8192
  %down_bit = shl i64 %down, 10
  %flush = and i64 %m, 32768
  %flush_bit = shl i64 %flush, 9
  %p = call ptr @llvm.threadlocal.address.p0(ptr @__xpatch_fpcr)
  %others = load i64, ptr %p, align 8
  %a = or i64 %others, %up_bit
  %b = or i64 %a, %down_bit
  %c = or i64 %b, %flush_bit
  ret i64 %c
}

define internal void @__xpatch_write_fpcr(i64 %v) {
  %others = and i64 %v, -29360129
  %p = call ptr @llvm.threadlocal.address.p0(ptr @__xpatch_fpcr)
  store i64 %others, ptr %p, align 8
  %w = trunc i64 %v to i32
  %up = lshr i32 %w, 8
  %up_bit = and i32 %up, 16384
  %down = lshr i32 %w, 10
  %down_bit = and i32 %down, 8192
  %flush = lshr i32 %w, 9
  %flush_bit = and i32 %flush, 32768
  %zero = lshr i32 %w, 18
  %zero_bit = and i32 %zero, 64
  %old = call i32 @__xpatch_read_mxcsr()
  %kept = and i32 %old, -57409
  %a = or i32 %kept, %up_bit
  %b = or i32 %a, %down_bit
  %c = or i32 %b, %flush_bit
  %d = or i32 %c, %zero_bit
  call void @__xpatch_write_mxcsr(i32 %d)
  ret void
}

; Bit 0 is the same. Bits 1 to 4 of fpsr are bits 2 to 5 of mxcsr.
define internal i64 @__xpatch_read_fpsr() {
  %mxcsr = call i32 @__xpatch_read_mxcsr()
  %invalid = and i32 %mxcsr, 1
  %shifted = lshr i32 %mxcsr, 1
  %others = and i32 %shifted, 30
  %flags = or i32 %invalid, %others
  %r = zext i32 %flags to i64
  ret i64 %r
}

define internal void @__xpatch_write_fpsr(i64 %v) {
  %w = trunc i64 %v to i32
  %invalid = and i32 %w, 1
  %others = and i32 %w, 30
  %shifted = shl i32 %others, 1
  %flags = or i32 %invalid, %shifted
  %old = call i32 @__xpatch_read_mxcsr()
  %kept = and i32 %old, -64
  %new = or i32 %kept, %flags
  call void @__xpatch_write_mxcsr(i32 %new)
  ret void
}

; The conversion of x86_64 without F16C always rounds to the nearest half. Adding 2^52 units of
; the last place rounds with the current mode, and the conversion is exact after that.
define internal half @__xpatch_to_half(double %x) strictfp {
  %bits = bitcast double %x to i64
  %sign = and i64 %bits, -9223372036854775808
  %exp = and i64 %bits, 9218868437227405312
  %special = icmp eq i64 %exp, 9218868437227405312
  br i1 %special, label %exact, label %finite
finite:
  %low = icmp ult i64 %exp, 4544132024016830464
  %exp1 = select i1 %low, i64 4544132024016830464, i64 %exp
  %high = icmp ugt i64 %exp1, 4683743612465315840
  %exp2 = select i1 %high, i64 4683743612465315840, i64 %exp1
  %unit = add i64 %exp2, 189151184349560832
  %signed_unit = or i64 %unit, %sign
  %c = bitcast i64 %signed_unit to double
  %sum = call double @llvm.experimental.constrained.fadd.f64(double %x, double %c, metadata !"round.dynamic", metadata !"fpexcept.strict") strictfp
  %diff = call double @llvm.experimental.constrained.fsub.f64(double %sum, double %c, metadata !"round.dynamic", metadata !"fpexcept.strict") strictfp
  %diff_bits = bitcast double %diff to i64
  %abs = and i64 %diff_bits, 9223372036854775807
  %rounded_bits = or i64 %abs, %sign
  %rounded = bitcast i64 %rounded_bits to double
  %too_large = icmp uge i64 %abs, 4679240012837945344
  br i1 %too_large, label %overflow, label %fits
fits:
  %x_abs = and i64 %bits, 9223372036854775807
  %is_tiny = icmp ult i64 %x_abs, 4544132024016830464
  %is_inexact = icmp ne i64 %rounded_bits, %bits
  %underflows = and i1 %is_tiny, %is_inexact
  br i1 %underflows, label %underflow, label %exact
underflow:
  %tiny = call double @llvm.experimental.constrained.fmul.f64(double 0x0010000000000000, double 0x0010000000000000, metadata !"round.dynamic", metadata !"fpexcept.strict") strictfp
  br label %exact
exact:
  %y = phi double [ %x, %0 ], [ %rounded, %fits ], [ %rounded, %underflow ]
  %half = call half @llvm.experimental.constrained.fptrunc.f16.f64(double %y, metadata !"round.dynamic", metadata !"fpexcept.strict") strictfp
  ret half %half
overflow:
  %scaled = call double @llvm.experimental.constrained.fmul.f64(double %rounded, double 0x7EF0000000000000, metadata !"round.dynamic", metadata !"fpexcept.strict") strictfp
  %scaled_bits = bitcast double %scaled to i64
  %scaled_abs = and i64 %scaled_bits, 9223372036854775807
  %is_inf = icmp eq i64 %scaled_abs, 9218868437227405312
  %largest = select i1 %is_inf, i16 31744, i16 31743
  %sign_high = lshr i64 %sign, 48
  %sign16 = trunc i64 %sign_high to i16
  %result = or i16 %largest, %sign16
  %result_half = bitcast i16 %result to half
  ret half %result_half
}
