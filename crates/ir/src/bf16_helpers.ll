; The bfloat dot products round to odd, flush subnormal numbers to zero and overflow to infinity.
define internal float @__xpatch_flush_f32(float %x) {
  %bits = bitcast float %x to i32
  %exponent = and i32 %bits, 2139095040
  %subnormal = icmp eq i32 %exponent, 0
  %sign = and i32 %bits, -2147483648
  %r = select i1 %subnormal, i32 %sign, i32 %bits
  %f = bitcast i32 %r to float
  ret float %f
}
define internal float @__xpatch_round_odd_f32(double %sum, i1 %inexact) {
  %bits = bitcast double %sum to i64
  %abs = and i64 %bits, 9223372036854775807
  %sign64 = lshr i64 %bits, 63
  %sign32 = trunc i64 %sign64 to i32
  %sign = shl i32 %sign32, 31
  %tail = and i64 %abs, 536870911
  %has_tail = icmp ne i64 %tail, 0
  %odd1 = or i1 %has_tail, %inexact
  %odd = zext i1 %odd1 to i32
  %top = lshr i64 %abs, 29
  %rebased = sub i64 %top, 7516192768
  %magnitude = trunc i64 %rebased to i32
  %normal = or i32 %magnitude, %odd
  %tiny = icmp ult i64 %abs, 4039728865751334912
  %huge = icmp uge i64 %abs, 5183643171103440896
  %r1 = select i1 %tiny, i32 0, i32 %normal
  %r2 = select i1 %huge, i32 2139095040, i32 %r1
  %signed = or i32 %r2, %sign
  %nan = fcmp uno double %sum, %sum
  %r3 = select i1 %nan, i32 2143289344, i32 %signed
  %f = bitcast i32 %r3 to float
  ret float %f
}
define internal float @__xpatch_add_odd_f32(float %a, float %b) {
  %x = fpext float %a to double
  %y = fpext float %b to double
  %sum = fadd double %x, %y
  %y1 = fsub double %sum, %x
  %x1 = fsub double %sum, %y1
  %ey = fsub double %y, %y1
  %ex = fsub double %x, %x1
  %err = fadd double %ex, %ey
  %inexact = fcmp one double %err, 0.0
  %err_neg = fcmp olt double %err, 0.0
  %sum_neg = fcmp olt double %sum, 0.0
  %opposite = xor i1 %err_neg, %sum_neg
  %above = and i1 %inexact, %opposite
  %step = sext i1 %above to i64
  %bits = bitcast double %sum to i64
  %lower = add i64 %bits, %step
  %toward_zero = bitcast i64 %lower to double
  %r = call float @__xpatch_round_odd_f32(double %toward_zero, i1 %inexact)
  ret float %r
}
define internal float @__xpatch_mul_bf16(i16 %a, i16 %b) {
  %a32 = zext i16 %a to i32
  %b32 = zext i16 %b to i32
  %ah = shl i32 %a32, 16
  %bh = shl i32 %b32, 16
  %af = bitcast i32 %ah to float
  %bf = bitcast i32 %bh to float
  %a0 = call float @__xpatch_flush_f32(float %af)
  %b0 = call float @__xpatch_flush_f32(float %bf)
  %x = fpext float %a0 to double
  %y = fpext float %b0 to double
  %product = fmul double %x, %y
  %r = call float @__xpatch_round_odd_f32(double %product, i1 false)
  ret float %r
}
define internal float @__xpatch_bfdot(float %acc, i16 %a0, i16 %b0, i16 %a1, i16 %b1) {
  %p0 = call float @__xpatch_mul_bf16(i16 %a0, i16 %b0)
  %p1 = call float @__xpatch_mul_bf16(i16 %a1, i16 %b1)
  %products = call float @__xpatch_add_odd_f32(float %p0, float %p1)
  %flushed = call float @__xpatch_flush_f32(float %acc)
  %r = call float @__xpatch_add_odd_f32(float %flushed, float %products)
  ret float %r
}
define internal i16 @__xpatch_bfcvt(i32 %bits) {
  %abs = and i32 %bits, 2147483647
  %nan = icmp ugt i32 %abs, 2139095040
  %high = lshr i32 %bits, 16
  %quiet = or i32 %high, 64
  %last = and i32 %high, 1
  %bias = add i32 %last, 32767
  %moved = add i32 %bits, %bias
  %rounded = lshr i32 %moved, 16
  %r = select i1 %nan, i32 %quiet, i32 %rounded
  %h = trunc i32 %r to i16
  ret i16 %h
}
