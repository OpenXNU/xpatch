define internal i64 @__xpatch_frecpx_core(i64 %bits, i32 %eb, i32 %fb) {
  %fb64 = zext i32 %fb to i64
  %eb64 = zext i32 %eb to i64
  %tot = add i64 %eb64, %fb64
  %sbit = shl i64 1, %tot
  %amask = sub i64 %sbit, 1
  %sign = and i64 %bits, %sbit
  %abs = and i64 %bits, %amask
  %sh_eb = shl i64 1, %eb64
  %emax = sub i64 %sh_eb, 1
  %inf = shl i64 %emax, %fb64
  %is_nan = icmp ugt i64 %abs, %inf
  br i1 %is_nan, label %nan, label %not_nan
nan:
  %fbm1 = sub i64 %fb64, 1
  %qbit = shl i64 1, %fbm1
  %q = or i64 %bits, %qbit
  ret i64 %q
not_nan:
  %is_z = icmp eq i64 %abs, 0
  br i1 %is_z, label %zero, label %not_z
zero:
  %em2 = sub i64 %emax, 1
  %zexp = shl i64 %em2, %fb64
  %zr = or i64 %sign, %zexp
  ret i64 %zr
not_z:
  %is_inf = icmp eq i64 %abs, %inf
  br i1 %is_inf, label %inf_lbl, label %fin
inf_lbl:
  ret i64 %sign
fin:
  %raw_e = lshr i64 %abs, %fb64
  %is_sub = icmp eq i64 %raw_e, 0
  %em1 = sub i64 %emax, 1
  %ne = sub i64 %emax, %raw_e
  %re = select i1 %is_sub, i64 %em1, i64 %ne
  %re_sh = shl i64 %re, %fb64
  %res = or i64 %sign, %re_sh
  ret i64 %res
}

define internal i64 @__xpatch_frecpe_core(i64 %bits, i32 %eb, i32 %fb) {
  %fb64 = zext i32 %fb to i64
  %eb64 = zext i32 %eb to i64
  %tot = add i64 %eb64, %fb64
  %sbit = shl i64 1, %tot
  %amask = sub i64 %sbit, 1
  %sign = and i64 %bits, %sbit
  %abs = and i64 %bits, %amask
  %eb_m1 = sub i64 %eb64, 1
  %sh_b = shl i64 1, %eb_m1
  %bias = sub i64 %sh_b, 1
  %sh_eb = shl i64 1, %eb64
  %emax = sub i64 %sh_eb, 1
  %inf = shl i64 %emax, %fb64
  %is_nan = icmp ugt i64 %abs, %inf
  br i1 %is_nan, label %nan, label %c0
nan:
  %fbm1 = sub i64 %fb64, 1
  %qbit = shl i64 1, %fbm1
  %qn = or i64 %bits, %qbit
  ret i64 %qn
c0:
  %is_z = icmp eq i64 %abs, 0
  br i1 %is_z, label %ret_inf, label %c1
ret_inf:
  %ri = or i64 %sign, %inf
  ret i64 %ri
c1:
  %is_inf = icmp eq i64 %abs, %inf
  br i1 %is_inf, label %ret_z, label %fin
ret_z:
  ret i64 %sign
fin:
  %raw_e = lshr i64 %abs, %fb64
  %sh_fb = shl i64 1, %fb64
  %fmask = sub i64 %sh_fb, 1
  %raw_f = and i64 %abs, %fmask
  %is_sub = icmp eq i64 %raw_e, 0
  %lz = call i64 @llvm.ctlz.i64(i64 %raw_f, i1 false)
  %off_lz = sub i64 63, %fb64
  %k_sub = sub i64 %lz, %off_lz
  %one_m_b = sub i64 1, %bias
  %e_sub = sub i64 %one_m_b, %k_sub
  %f_sh = shl i64 %raw_f, %k_sub
  %f_sub = and i64 %f_sh, %fmask
  %e_norm = sub i64 %raw_e, %bias
  %e = select i1 %is_sub, i64 %e_sub, i64 %e_norm
  %nf = select i1 %is_sub, i64 %f_sub, i64 %raw_f
  %fb_m8a = sub i64 %fb64, 8
  %top8 = lshr i64 %nf, %fb_m8a
  %a = or i64 256, %top8
  %two_a = shl i64 %a, 1
  %den = or i64 %two_a, 1
  %q = udiv i64 524288, %den
  %q1 = add i64 %q, 1
  %est = lshr i64 %q1, 1
  %neg_e = sub i64 -1, %e
  %re = add i64 %neg_e, %bias
  %ovf = icmp sge i64 %re, %emax
  br i1 %ovf, label %ret_inf, label %chk_norm
chk_norm:
  %is_n = icmp sgt i64 %re, 0
  br i1 %is_n, label %norm_out, label %chk_sub1
norm_out:
  %m8 = and i64 %est, 255
  %fb_m8 = sub i64 %fb64, 8
  %mf = shl i64 %m8, %fb_m8
  %ef = shl i64 %re, %fb64
  %o1 = or i64 %sign, %ef
  %o2 = or i64 %o1, %mf
  ret i64 %o2
chk_sub1:
  %is_s0 = icmp eq i64 %re, 0
  br i1 %is_s0, label %sub0, label %chk_sub2
sub0:
  %fb_m9 = sub i64 %fb64, 9
  %s0f = shl i64 %est, %fb_m9
  %s0r = or i64 %sign, %s0f
  ret i64 %s0r
chk_sub2:
  %is_s1 = icmp eq i64 %re, -1
  br i1 %is_s1, label %sub1, label %ret_z
sub1:
  %fb_m10 = sub i64 %fb64, 10
  %s1f = shl i64 %est, %fb_m10
  %s1r = or i64 %sign, %s1f
  ret i64 %s1r
}

define internal i64 @__xpatch_frsqrte_core(i64 %bits, i32 %eb, i32 %fb) {
  %fb64 = zext i32 %fb to i64
  %eb64 = zext i32 %eb to i64
  %tot = add i64 %eb64, %fb64
  %sbit = shl i64 1, %tot
  %amask = sub i64 %sbit, 1
  %sign = and i64 %bits, %sbit
  %abs = and i64 %bits, %amask
  %eb_m1 = sub i64 %eb64, 1
  %sh_b = shl i64 1, %eb_m1
  %bias = sub i64 %sh_b, 1
  %sh_eb = shl i64 1, %eb64
  %emax = sub i64 %sh_eb, 1
  %inf = shl i64 %emax, %fb64
  %fbm1 = sub i64 %fb64, 1
  %qbit = shl i64 1, %fbm1
  %is_nan = icmp ugt i64 %abs, %inf
  br i1 %is_nan, label %nan, label %c0
nan:
  %qn = or i64 %bits, %qbit
  ret i64 %qn
c0:
  %is_z = icmp eq i64 %abs, 0
  br i1 %is_z, label %ret_inf, label %c1
ret_inf:
  %ri = or i64 %sign, %inf
  ret i64 %ri
c1:
  %is_neg = icmp ne i64 %sign, 0
  br i1 %is_neg, label %cnan, label %c2
cnan:
  %cn = or i64 %inf, %qbit
  ret i64 %cn
c2:
  %is_inf = icmp eq i64 %abs, %inf
  br i1 %is_inf, label %ret_z, label %fin
ret_z:
  ret i64 0
fin:
  %raw_e = lshr i64 %abs, %fb64
  %sh_fb = shl i64 1, %fb64
  %fmask = sub i64 %sh_fb, 1
  %raw_f = and i64 %abs, %fmask
  %is_sub = icmp eq i64 %raw_e, 0
  %lz = call i64 @llvm.ctlz.i64(i64 %raw_f, i1 false)
  %off_lz = sub i64 63, %fb64
  %k_sub = sub i64 %lz, %off_lz
  %one_m_b = sub i64 1, %bias
  %e_sub = sub i64 %one_m_b, %k_sub
  %f_sh = shl i64 %raw_f, %k_sub
  %f_sub = and i64 %f_sh, %fmask
  %e_norm = sub i64 %raw_e, %bias
  %e = select i1 %is_sub, i64 %e_sub, i64 %e_norm
  %nf = select i1 %is_sub, i64 %f_sub, i64 %raw_f
  %e_low = and i64 %e, 1
  %odd = icmp ne i64 %e_low, 0
  %fb_m7 = sub i64 %fb64, 7
  %fb_m8 = sub i64 %fb64, 8
  %t7 = lshr i64 %nf, %fb_m7
  %t8 = lshr i64 %nf, %fb_m8
  %a_ev = or i64 128, %t7
  %a_od = or i64 256, %t8
  %a = select i1 %odd, i64 %a_od, i64 %a_ev
  %two_a = shl i64 %a, 1
  %s_lo = or i64 %two_a, 1
  %a_even = and i64 %a, -2
  %a_o1 = or i64 %a_even, 1
  %s_hi = shl i64 %a_o1, 1
  %s = select i1 %odd, i64 %s_hi, i64 %s_lo
  %sf = uitofp i64 %s to double
  %rat = fdiv double 268435455.0, %sf
  %sq = call double @llvm.sqrt.f64(double %rat)
  %b = fptoui double %sq to i64
  %b1 = add i64 %b, 1
  %est = lshr i64 %b1, 1
  %e_m1 = sub i64 %e, 1
  %e_m = select i1 %odd, i64 %e_m1, i64 %e
  %e_h = ashr i64 %e_m, 1
  %re0 = sub i64 -1, %e_h
  %re = add i64 %re0, %bias
  %m8 = and i64 %est, 255
  %mf = shl i64 %m8, %fb_m8
  %ef = shl i64 %re, %fb64
  %out = or i64 %ef, %mf
  ret i64 %out
}

define internal half @__xpatch_frecpx_f16(half %x) {
  %i = bitcast half %x to i16
  %w = zext i16 %i to i64
  %r = call i64 @__xpatch_frecpx_core(i64 %w, i32 5, i32 10)
  %t = trunc i64 %r to i16
  %o = bitcast i16 %t to half
  ret half %o
}
define internal float @__xpatch_frecpx_f32(float %x) {
  %i = bitcast float %x to i32
  %w = zext i32 %i to i64
  %r = call i64 @__xpatch_frecpx_core(i64 %w, i32 8, i32 23)
  %t = trunc i64 %r to i32
  %o = bitcast i32 %t to float
  ret float %o
}
define internal double @__xpatch_frecpx_f64(double %x) {
  %w = bitcast double %x to i64
  %r = call i64 @__xpatch_frecpx_core(i64 %w, i32 11, i32 52)
  %o = bitcast i64 %r to double
  ret double %o
}
define internal half @__xpatch_frecpe_f16(half %x) {
  %i = bitcast half %x to i16
  %w = zext i16 %i to i64
  %r = call i64 @__xpatch_frecpe_core(i64 %w, i32 5, i32 10)
  %t = trunc i64 %r to i16
  %o = bitcast i16 %t to half
  ret half %o
}
define internal float @__xpatch_frecpe_f32(float %x) {
  %i = bitcast float %x to i32
  %w = zext i32 %i to i64
  %r = call i64 @__xpatch_frecpe_core(i64 %w, i32 8, i32 23)
  %t = trunc i64 %r to i32
  %o = bitcast i32 %t to float
  ret float %o
}
define internal double @__xpatch_frecpe_f64(double %x) {
  %w = bitcast double %x to i64
  %r = call i64 @__xpatch_frecpe_core(i64 %w, i32 11, i32 52)
  %o = bitcast i64 %r to double
  ret double %o
}
define internal half @__xpatch_frsqrte_f16(half %x) {
  %i = bitcast half %x to i16
  %w = zext i16 %i to i64
  %r = call i64 @__xpatch_frsqrte_core(i64 %w, i32 5, i32 10)
  %t = trunc i64 %r to i16
  %o = bitcast i16 %t to half
  ret half %o
}
define internal float @__xpatch_frsqrte_f32(float %x) {
  %i = bitcast float %x to i32
  %w = zext i32 %i to i64
  %r = call i64 @__xpatch_frsqrte_core(i64 %w, i32 8, i32 23)
  %t = trunc i64 %r to i32
  %o = bitcast i32 %t to float
  ret float %o
}
define internal double @__xpatch_frsqrte_f64(double %x) {
  %w = bitcast double %x to i64
  %r = call i64 @__xpatch_frsqrte_core(i64 %w, i32 11, i32 52)
  %o = bitcast i64 %r to double
  ret double %o
}
define internal <4 x i32> @__xpatch_fptosi_sat_v4i32(<4 x float> %x) alwaysinline {
  %cv = call <4 x i32> @llvm.x86.sse2.cvttps2dq(<4 x float> %x)
  %is_hi = fcmp oge <4 x float> %x, <float 2.147483648e+09, float 2.147483648e+09, float 2.147483648e+09, float 2.147483648e+09>
  %hi_m = sext <4 x i1> %is_hi to <4 x i32>
  %r1 = xor <4 x i32> %cv, %hi_m
  %is_ord = fcmp ord <4 x float> %x, %x
  %ord_m = sext <4 x i1> %is_ord to <4 x i32>
  %r2 = and <4 x i32> %r1, %ord_m
  ret <4 x i32> %r2
}
define internal <4 x i32> @__xpatch_fptoui_sat_v4i32(<4 x float> %x) alwaysinline {
  %ge_lo = fcmp oge <4 x float> %x, zeroinitializer
  %lt_hi = fcmp olt <4 x float> %x, <float 4.294967296e+09, float 4.294967296e+09, float 4.294967296e+09, float 4.294967296e+09>
  %in_range = and <4 x i1> %ge_lo, %lt_hi
  %safe = select <4 x i1> %in_range, <4 x float> %x, <4 x float> zeroinitializer
  %cv = fptoui <4 x float> %safe to <4 x i32>
  %is_hi = fcmp oge <4 x float> %x, <float 4.294967296e+09, float 4.294967296e+09, float 4.294967296e+09, float 4.294967296e+09>
  %r = select <4 x i1> %is_hi, <4 x i32> <i32 -1, i32 -1, i32 -1, i32 -1>, <4 x i32> %cv
  ret <4 x i32> %r
}
