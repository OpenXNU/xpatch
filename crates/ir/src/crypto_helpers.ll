@__xpatch_aes_sbox = internal constant [256 x i8] [
  i8 99, i8 124, i8 119, i8 123, i8 -14, i8 107, i8 111, i8 -59,
  i8 48, i8 1, i8 103, i8 43, i8 -2, i8 -41, i8 -85, i8 118,
  i8 -54, i8 -126, i8 -55, i8 125, i8 -6, i8 89, i8 71, i8 -16,
  i8 -83, i8 -44, i8 -94, i8 -81, i8 -100, i8 -92, i8 114, i8 -64,
  i8 -73, i8 -3, i8 -109, i8 38, i8 54, i8 63, i8 -9, i8 -52,
  i8 52, i8 -91, i8 -27, i8 -15, i8 113, i8 -40, i8 49, i8 21,
  i8 4, i8 -57, i8 35, i8 -61, i8 24, i8 -106, i8 5, i8 -102,
  i8 7, i8 18, i8 -128, i8 -30, i8 -21, i8 39, i8 -78, i8 117,
  i8 9, i8 -125, i8 44, i8 26, i8 27, i8 110, i8 90, i8 -96,
  i8 82, i8 59, i8 -42, i8 -77, i8 41, i8 -29, i8 47, i8 -124,
  i8 83, i8 -47, i8 0, i8 -19, i8 32, i8 -4, i8 -79, i8 91,
  i8 106, i8 -53, i8 -66, i8 57, i8 74, i8 76, i8 88, i8 -49,
  i8 -48, i8 -17, i8 -86, i8 -5, i8 67, i8 77, i8 51, i8 -123,
  i8 69, i8 -7, i8 2, i8 127, i8 80, i8 60, i8 -97, i8 -88,
  i8 81, i8 -93, i8 64, i8 -113, i8 -110, i8 -99, i8 56, i8 -11,
  i8 -68, i8 -74, i8 -38, i8 33, i8 16, i8 -1, i8 -13, i8 -46,
  i8 -51, i8 12, i8 19, i8 -20, i8 95, i8 -105, i8 68, i8 23,
  i8 -60, i8 -89, i8 126, i8 61, i8 100, i8 93, i8 25, i8 115,
  i8 96, i8 -127, i8 79, i8 -36, i8 34, i8 42, i8 -112, i8 -120,
  i8 70, i8 -18, i8 -72, i8 20, i8 -34, i8 94, i8 11, i8 -37,
  i8 -32, i8 50, i8 58, i8 10, i8 73, i8 6, i8 36, i8 92,
  i8 -62, i8 -45, i8 -84, i8 98, i8 -111, i8 -107, i8 -28, i8 121,
  i8 -25, i8 -56, i8 55, i8 109, i8 -115, i8 -43, i8 78, i8 -87,
  i8 108, i8 86, i8 -12, i8 -22, i8 101, i8 122, i8 -82, i8 8,
  i8 -70, i8 120, i8 37, i8 46, i8 28, i8 -90, i8 -76, i8 -58,
  i8 -24, i8 -35, i8 116, i8 31, i8 75, i8 -67, i8 -117, i8 -118,
  i8 112, i8 62, i8 -75, i8 102, i8 72, i8 3, i8 -10, i8 14,
  i8 97, i8 53, i8 87, i8 -71, i8 -122, i8 -63, i8 29, i8 -98,
  i8 -31, i8 -8, i8 -104, i8 17, i8 105, i8 -39, i8 -114, i8 -108,
  i8 -101, i8 30, i8 -121, i8 -23, i8 -50, i8 85, i8 40, i8 -33,
  i8 -116, i8 -95, i8 -119, i8 13, i8 -65, i8 -26, i8 66, i8 104,
  i8 65, i8 -103, i8 45, i8 15, i8 -80, i8 84, i8 -69, i8 22
]

@__xpatch_aes_isbox = internal constant [256 x i8] [
  i8 82, i8 9, i8 106, i8 -43, i8 48, i8 54, i8 -91, i8 56,
  i8 -65, i8 64, i8 -93, i8 -98, i8 -127, i8 -13, i8 -41, i8 -5,
  i8 124, i8 -29, i8 57, i8 -126, i8 -101, i8 47, i8 -1, i8 -121,
  i8 52, i8 -114, i8 67, i8 68, i8 -60, i8 -34, i8 -23, i8 -53,
  i8 84, i8 123, i8 -108, i8 50, i8 -90, i8 -62, i8 35, i8 61,
  i8 -18, i8 76, i8 -107, i8 11, i8 66, i8 -6, i8 -61, i8 78,
  i8 8, i8 46, i8 -95, i8 102, i8 40, i8 -39, i8 36, i8 -78,
  i8 118, i8 91, i8 -94, i8 73, i8 109, i8 -117, i8 -47, i8 37,
  i8 114, i8 -8, i8 -10, i8 100, i8 -122, i8 104, i8 -104, i8 22,
  i8 -44, i8 -92, i8 92, i8 -52, i8 93, i8 101, i8 -74, i8 -110,
  i8 108, i8 112, i8 72, i8 80, i8 -3, i8 -19, i8 -71, i8 -38,
  i8 94, i8 21, i8 70, i8 87, i8 -89, i8 -115, i8 -99, i8 -124,
  i8 -112, i8 -40, i8 -85, i8 0, i8 -116, i8 -68, i8 -45, i8 10,
  i8 -9, i8 -28, i8 88, i8 5, i8 -72, i8 -77, i8 69, i8 6,
  i8 -48, i8 44, i8 30, i8 -113, i8 -54, i8 63, i8 15, i8 2,
  i8 -63, i8 -81, i8 -67, i8 3, i8 1, i8 19, i8 -118, i8 107,
  i8 58, i8 -111, i8 17, i8 65, i8 79, i8 103, i8 -36, i8 -22,
  i8 -105, i8 -14, i8 -49, i8 -50, i8 -16, i8 -76, i8 -26, i8 115,
  i8 -106, i8 -84, i8 116, i8 34, i8 -25, i8 -83, i8 53, i8 -123,
  i8 -30, i8 -7, i8 55, i8 -24, i8 28, i8 117, i8 -33, i8 110,
  i8 71, i8 -15, i8 26, i8 113, i8 29, i8 41, i8 -59, i8 -119,
  i8 111, i8 -73, i8 98, i8 14, i8 -86, i8 24, i8 -66, i8 27,
  i8 -4, i8 86, i8 62, i8 75, i8 -58, i8 -46, i8 121, i8 32,
  i8 -102, i8 -37, i8 -64, i8 -2, i8 120, i8 -51, i8 90, i8 -12,
  i8 31, i8 -35, i8 -88, i8 51, i8 -120, i8 7, i8 -57, i8 49,
  i8 -79, i8 18, i8 16, i8 89, i8 39, i8 -128, i8 -20, i8 95,
  i8 96, i8 81, i8 127, i8 -87, i8 25, i8 -75, i8 74, i8 13,
  i8 45, i8 -27, i8 122, i8 -97, i8 -109, i8 -55, i8 -100, i8 -17,
  i8 -96, i8 -32, i8 59, i8 77, i8 -82, i8 42, i8 -11, i8 -80,
  i8 -56, i8 -21, i8 -69, i8 60, i8 -125, i8 83, i8 -103, i8 97,
  i8 23, i8 43, i8 4, i8 126, i8 -70, i8 119, i8 -42, i8 38,
  i8 -31, i8 105, i8 20, i8 99, i8 85, i8 33, i8 12, i8 125
]

define internal i32 @__xpatch_crc32(i32 %acc, i64 %data, i32 %bits, i32 %poly) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %c = phi i32 [ %acc, %entry ], [ %nc, %loop ]
  %d = phi i64 [ %data, %entry ], [ %nd, %loop ]
  %db = trunc i64 %d to i32
  %x = xor i32 %c, %db
  %bit = and i32 %x, 1
  %sh = lshr i32 %c, 1
  %is1 = icmp ne i32 %bit, 0
  %p = select i1 %is1, i32 %poly, i32 0
  %nc = xor i32 %sh, %p
  %nd = lshr i64 %d, 1
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, %bits
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %nc
}

define internal i128 @__xpatch_pmull64(i64 %a, i64 %b) {
entry:
  %aw = zext i64 %a to i128
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %acc = phi i128 [ 0, %entry ], [ %nacc, %loop ]
  %cur = phi i128 [ %aw, %entry ], [ %ncur, %loop ]
  %bb = phi i64 [ %b, %entry ], [ %nbb, %loop ]
  %bit = and i64 %bb, 1
  %is1 = icmp ne i64 %bit, 0
  %add = select i1 %is1, i128 %cur, i128 0
  %nacc = xor i128 %acc, %add
  %ncur = shl i128 %cur, 1
  %nbb = lshr i64 %bb, 1
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 64
  br i1 %done, label %exit, label %loop
exit:
  ret i128 %nacc
}

define internal i16 @__xpatch_pmull8(i8 %a, i8 %b) {
entry:
  %aw = zext i8 %a to i16
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %acc = phi i16 [ 0, %entry ], [ %nacc, %loop ]
  %cur = phi i16 [ %aw, %entry ], [ %ncur, %loop ]
  %bb = phi i8 [ %b, %entry ], [ %nbb, %loop ]
  %bit = and i8 %bb, 1
  %is1 = icmp ne i8 %bit, 0
  %add = select i1 %is1, i16 %cur, i16 0
  %nacc = xor i16 %acc, %add
  %ncur = shl i16 %cur, 1
  %nbb = lshr i8 %bb, 1
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 8
  br i1 %done, label %exit, label %loop
exit:
  ret i16 %nacc
}

define internal i8 @__xpatch_gf_xtime(i8 %x) {
  %sh = shl i8 %x, 1
  %hi = icmp slt i8 %x, 0
  %m = select i1 %hi, i8 27, i8 0
  %r = xor i8 %sh, %m
  ret i8 %r
}

define internal i8 @__xpatch_gf_mul(i8 %a, i8 %b) {
entry:
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %acc = phi i8 [ 0, %entry ], [ %nacc, %loop ]
  %ca = phi i8 [ %a, %entry ], [ %nca, %loop ]
  %cb = phi i8 [ %b, %entry ], [ %ncb, %loop ]
  %bit = and i8 %cb, 1
  %is1 = icmp ne i8 %bit, 0
  %add = select i1 %is1, i8 %ca, i8 0
  %nacc = xor i8 %acc, %add
  %nca = call i8 @__xpatch_gf_xtime(i8 %ca)
  %ncb = lshr i8 %cb, 1
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 8
  br i1 %done, label %exit, label %loop
exit:
  ret i8 %nacc
}

define internal <16 x i8> @__xpatch_aese(<16 x i8> %d, <16 x i8> %n) {
entry:
  %x = xor <16 x i8> %d, %n
  %sr = shufflevector <16 x i8> %x, <16 x i8> poison, <16 x i32> <i32 0, i32 5, i32 10, i32 15, i32 4, i32 9, i32 14, i32 3, i32 8, i32 13, i32 2, i32 7, i32 12, i32 1, i32 6, i32 11>
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %out = phi <16 x i8> [ zeroinitializer, %entry ], [ %nout, %loop ]
  %b = extractelement <16 x i8> %sr, i32 %i
  %idx = zext i8 %b to i64
  %p = getelementptr inbounds [256 x i8], ptr @__xpatch_aes_sbox, i64 0, i64 %idx
  %sb = load i8, ptr %p, align 1
  %nout = insertelement <16 x i8> %out, i8 %sb, i32 %i
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 16
  br i1 %done, label %exit, label %loop
exit:
  ret <16 x i8> %nout
}

define internal <16 x i8> @__xpatch_aesd(<16 x i8> %d, <16 x i8> %n) {
entry:
  %x = xor <16 x i8> %d, %n
  %sr = shufflevector <16 x i8> %x, <16 x i8> poison, <16 x i32> <i32 0, i32 13, i32 10, i32 7, i32 4, i32 1, i32 14, i32 11, i32 8, i32 5, i32 2, i32 15, i32 12, i32 9, i32 6, i32 3>
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %out = phi <16 x i8> [ zeroinitializer, %entry ], [ %nout, %loop ]
  %b = extractelement <16 x i8> %sr, i32 %i
  %idx = zext i8 %b to i64
  %p = getelementptr inbounds [256 x i8], ptr @__xpatch_aes_isbox, i64 0, i64 %idx
  %sb = load i8, ptr %p, align 1
  %nout = insertelement <16 x i8> %out, i8 %sb, i32 %i
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 16
  br i1 %done, label %exit, label %loop
exit:
  ret <16 x i8> %nout
}

define internal <16 x i8> @__xpatch_aesmc(<16 x i8> %v) {
entry:
  br label %loop
loop:
  %c = phi i32 [ 0, %entry ], [ %nc, %loop ]
  %out = phi <16 x i8> [ zeroinitializer, %entry ], [ %o3, %loop ]
  %i0 = shl i32 %c, 2
  %i1 = or i32 %i0, 1
  %i2 = or i32 %i0, 2
  %i3 = or i32 %i0, 3
  %s0 = extractelement <16 x i8> %v, i32 %i0
  %s1 = extractelement <16 x i8> %v, i32 %i1
  %s2 = extractelement <16 x i8> %v, i32 %i2
  %s3 = extractelement <16 x i8> %v, i32 %i3
  %t01 = xor i8 %s0, %s1
  %t23 = xor i8 %s2, %s3
  %all = xor i8 %t01, %t23
  %x01 = call i8 @__xpatch_gf_xtime(i8 %t01)
  %t12 = xor i8 %s1, %s2
  %x12 = call i8 @__xpatch_gf_xtime(i8 %t12)
  %x23 = call i8 @__xpatch_gf_xtime(i8 %t23)
  %t30 = xor i8 %s3, %s0
  %x30 = call i8 @__xpatch_gf_xtime(i8 %t30)
  %r0a = xor i8 %s0, %all
  %r0 = xor i8 %r0a, %x01
  %r1a = xor i8 %s1, %all
  %r1 = xor i8 %r1a, %x12
  %r2a = xor i8 %s2, %all
  %r2 = xor i8 %r2a, %x23
  %r3a = xor i8 %s3, %all
  %r3 = xor i8 %r3a, %x30
  %o0 = insertelement <16 x i8> %out, i8 %r0, i32 %i0
  %o1 = insertelement <16 x i8> %o0, i8 %r1, i32 %i1
  %o2 = insertelement <16 x i8> %o1, i8 %r2, i32 %i2
  %o3 = insertelement <16 x i8> %o2, i8 %r3, i32 %i3
  %nc = add i32 %c, 1
  %done = icmp eq i32 %nc, 4
  br i1 %done, label %exit, label %loop
exit:
  ret <16 x i8> %o3
}

define internal <16 x i8> @__xpatch_aesimc(<16 x i8> %v) {
entry:
  br label %loop
loop:
  %c = phi i32 [ 0, %entry ], [ %nc, %loop ]
  %out = phi <16 x i8> [ zeroinitializer, %entry ], [ %o3, %loop ]
  %i0 = shl i32 %c, 2
  %i1 = or i32 %i0, 1
  %i2 = or i32 %i0, 2
  %i3 = or i32 %i0, 3
  %s0 = extractelement <16 x i8> %v, i32 %i0
  %s1 = extractelement <16 x i8> %v, i32 %i1
  %s2 = extractelement <16 x i8> %v, i32 %i2
  %s3 = extractelement <16 x i8> %v, i32 %i3
  %m0e = call i8 @__xpatch_gf_mul(i8 %s0, i8 14)
  %m1b = call i8 @__xpatch_gf_mul(i8 %s1, i8 11)
  %m2d = call i8 @__xpatch_gf_mul(i8 %s2, i8 13)
  %m39 = call i8 @__xpatch_gf_mul(i8 %s3, i8 9)
  %r0a = xor i8 %m0e, %m1b
  %r0b = xor i8 %m2d, %m39
  %r0 = xor i8 %r0a, %r0b
  %m09 = call i8 @__xpatch_gf_mul(i8 %s0, i8 9)
  %m1e = call i8 @__xpatch_gf_mul(i8 %s1, i8 14)
  %m2b = call i8 @__xpatch_gf_mul(i8 %s2, i8 11)
  %m3d = call i8 @__xpatch_gf_mul(i8 %s3, i8 13)
  %r1a = xor i8 %m09, %m1e
  %r1b = xor i8 %m2b, %m3d
  %r1 = xor i8 %r1a, %r1b
  %m0d = call i8 @__xpatch_gf_mul(i8 %s0, i8 13)
  %m19 = call i8 @__xpatch_gf_mul(i8 %s1, i8 9)
  %m2e = call i8 @__xpatch_gf_mul(i8 %s2, i8 14)
  %m3b = call i8 @__xpatch_gf_mul(i8 %s3, i8 11)
  %r2a = xor i8 %m0d, %m19
  %r2b = xor i8 %m2e, %m3b
  %r2 = xor i8 %r2a, %r2b
  %m0b = call i8 @__xpatch_gf_mul(i8 %s0, i8 11)
  %m1d = call i8 @__xpatch_gf_mul(i8 %s1, i8 13)
  %m29 = call i8 @__xpatch_gf_mul(i8 %s2, i8 9)
  %m3e = call i8 @__xpatch_gf_mul(i8 %s3, i8 14)
  %r3a = xor i8 %m0b, %m1d
  %r3b = xor i8 %m29, %m3e
  %r3 = xor i8 %r3a, %r3b
  %o0 = insertelement <16 x i8> %out, i8 %r0, i32 %i0
  %o1 = insertelement <16 x i8> %o0, i8 %r1, i32 %i1
  %o2 = insertelement <16 x i8> %o1, i8 %r2, i32 %i2
  %o3 = insertelement <16 x i8> %o2, i8 %r3, i32 %i3
  %nc = add i32 %c, 1
  %done = icmp eq i32 %nc, 4
  br i1 %done, label %exit, label %loop
exit:
  ret <16 x i8> %o3
}

define internal <4 x i32> @__xpatch_sha1_round(<4 x i32> %d, i32 %e0, <4 x i32> %m, i32 %mode) {
entry:
  %a0 = extractelement <4 x i32> %d, i32 0
  %b0 = extractelement <4 x i32> %d, i32 1
  %c0 = extractelement <4 x i32> %d, i32 2
  %d0 = extractelement <4 x i32> %d, i32 3
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %a = phi i32 [ %a0, %entry ], [ %na, %loop ]
  %b = phi i32 [ %b0, %entry ], [ %a, %loop ]
  %c = phi i32 [ %c0, %entry ], [ %nc, %loop ]
  %dd = phi i32 [ %d0, %entry ], [ %c, %loop ]
  %e = phi i32 [ %e0, %entry ], [ %dd, %loop ]
  %w = extractelement <4 x i32> %m, i32 %i
  %cd = xor i32 %c, %dd
  %cdb = and i32 %cd, %b
  %fc = xor i32 %cdb, %dd
  %fp0 = xor i32 %b, %c
  %fp = xor i32 %fp0, %dd
  %bc = and i32 %b, %c
  %boc = or i32 %b, %c
  %bocd = and i32 %boc, %dd
  %fm = or i32 %bc, %bocd
  %is_c = icmp eq i32 %mode, 0
  %is_p = icmp eq i32 %mode, 1
  %f1 = select i1 %is_p, i32 %fp, i32 %fm
  %f = select i1 %is_c, i32 %fc, i32 %f1
  %ra = call i32 @llvm.fshr.i32(i32 %a, i32 %a, i32 27)
  %s0 = add i32 %e, %f
  %s1 = add i32 %s0, %ra
  %na = add i32 %s1, %w
  %nc = call i32 @llvm.fshr.i32(i32 %b, i32 %b, i32 2)
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 4
  br i1 %done, label %exit, label %loop
exit:
  %r0 = insertelement <4 x i32> poison, i32 %na, i32 0
  %r1 = insertelement <4 x i32> %r0, i32 %a, i32 1
  %r2 = insertelement <4 x i32> %r1, i32 %nc, i32 2
  %r3 = insertelement <4 x i32> %r2, i32 %c, i32 3
  ret <4 x i32> %r3
}

define internal <4 x i32> @__xpatch_sha256h(<4 x i32> %d, <4 x i32> %n, <4 x i32> %m, i1 %h2) {
entry:
  %a0 = extractelement <4 x i32> %d, i32 0
  %b0 = extractelement <4 x i32> %d, i32 1
  %c0 = extractelement <4 x i32> %d, i32 2
  %d0 = extractelement <4 x i32> %d, i32 3
  %e0 = extractelement <4 x i32> %n, i32 0
  %f0 = extractelement <4 x i32> %n, i32 1
  %g0 = extractelement <4 x i32> %n, i32 2
  %h0 = extractelement <4 x i32> %n, i32 3
  br label %loop
loop:
  %i = phi i32 [ 0, %entry ], [ %ni, %loop ]
  %a = phi i32 [ %a0, %entry ], [ %na, %loop ]
  %b = phi i32 [ %b0, %entry ], [ %a, %loop ]
  %c = phi i32 [ %c0, %entry ], [ %b, %loop ]
  %dd = phi i32 [ %d0, %entry ], [ %c, %loop ]
  %e = phi i32 [ %e0, %entry ], [ %ne, %loop ]
  %f = phi i32 [ %f0, %entry ], [ %e, %loop ]
  %g = phi i32 [ %g0, %entry ], [ %f, %loop ]
  %h = phi i32 [ %h0, %entry ], [ %g, %loop ]
  %w = extractelement <4 x i32> %m, i32 %i
  %fg = xor i32 %f, %g
  %fge = and i32 %fg, %e
  %ch = xor i32 %fge, %g
  %ab = and i32 %a, %b
  %aob = or i32 %a, %b
  %aobc = and i32 %aob, %c
  %maj = or i32 %ab, %aobc
  %e6 = call i32 @llvm.fshr.i32(i32 %e, i32 %e, i32 6)
  %e11 = call i32 @llvm.fshr.i32(i32 %e, i32 %e, i32 11)
  %e25 = call i32 @llvm.fshr.i32(i32 %e, i32 %e, i32 25)
  %s1a = xor i32 %e6, %e11
  %s1 = xor i32 %s1a, %e25
  %a2 = call i32 @llvm.fshr.i32(i32 %a, i32 %a, i32 2)
  %a13 = call i32 @llvm.fshr.i32(i32 %a, i32 %a, i32 13)
  %a22 = call i32 @llvm.fshr.i32(i32 %a, i32 %a, i32 22)
  %s0a = xor i32 %a2, %a13
  %s0 = xor i32 %s0a, %a22
  %t1a = add i32 %h, %s1
  %t1b = add i32 %t1a, %ch
  %t1 = add i32 %t1b, %w
  %t2 = add i32 %s0, %maj
  %ne = add i32 %dd, %t1
  %na = add i32 %t1, %t2
  %ni = add i32 %i, 1
  %done = icmp eq i32 %ni, 4
  br i1 %done, label %exit, label %loop
exit:
  %x0 = select i1 %h2, i32 %ne, i32 %na
  %x1 = select i1 %h2, i32 %e, i32 %a
  %x2 = select i1 %h2, i32 %f, i32 %b
  %x3 = select i1 %h2, i32 %g, i32 %c
  %r0 = insertelement <4 x i32> poison, i32 %x0, i32 0
  %r1 = insertelement <4 x i32> %r0, i32 %x1, i32 1
  %r2 = insertelement <4 x i32> %r1, i32 %x2, i32 2
  %r3 = insertelement <4 x i32> %r2, i32 %x3, i32 3
  ret <4 x i32> %r3
}

define internal i32 @__xpatch_sha256_sig0(i32 %x) {
  %r7 = call i32 @llvm.fshr.i32(i32 %x, i32 %x, i32 7)
  %r18 = call i32 @llvm.fshr.i32(i32 %x, i32 %x, i32 18)
  %s3 = lshr i32 %x, 3
  %a = xor i32 %r7, %r18
  %b = xor i32 %a, %s3
  ret i32 %b
}

define internal i32 @__xpatch_sha256_sig1(i32 %x) {
  %r17 = call i32 @llvm.fshr.i32(i32 %x, i32 %x, i32 17)
  %r19 = call i32 @llvm.fshr.i32(i32 %x, i32 %x, i32 19)
  %s10 = lshr i32 %x, 10
  %a = xor i32 %r17, %r19
  %b = xor i32 %a, %s10
  ret i32 %b
}

define internal i64 @__xpatch_sha512_sig0(i64 %x) {
  %r1 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 1)
  %r8 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 8)
  %s7 = lshr i64 %x, 7
  %a = xor i64 %r1, %r8
  %b = xor i64 %a, %s7
  ret i64 %b
}

define internal i64 @__xpatch_sha512_sig1(i64 %x) {
  %r19 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 19)
  %r61 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 61)
  %s6 = lshr i64 %x, 6
  %a = xor i64 %r19, %r61
  %b = xor i64 %a, %s6
  ret i64 %b
}

define internal i64 @__xpatch_sha512_S0(i64 %x) {
  %r28 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 28)
  %r34 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 34)
  %r39 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 39)
  %a = xor i64 %r28, %r34
  %b = xor i64 %a, %r39
  ret i64 %b
}

define internal i64 @__xpatch_sha512_S1(i64 %x) {
  %r14 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 14)
  %r18 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 18)
  %r41 = call i64 @llvm.fshr.i64(i64 %x, i64 %x, i64 41)
  %a = xor i64 %r14, %r18
  %b = xor i64 %a, %r41
  ret i64 %b
}

define internal <2 x i64> @__xpatch_sha512h(<2 x i64> %d, <2 x i64> %n, <2 x i64> %m) {
  %d0 = extractelement <2 x i64> %d, i32 0
  %d1 = extractelement <2 x i64> %d, i32 1
  %n0 = extractelement <2 x i64> %n, i32 0
  %n1 = extractelement <2 x i64> %n, i32 1
  %m0 = extractelement <2 x i64> %m, i32 0
  %m1 = extractelement <2 x i64> %m, i32 1
  %s1a = call i64 @__xpatch_sha512_S1(i64 %m1)
  %ch1x = xor i64 %n0, %n1
  %ch1y = and i64 %ch1x, %m1
  %ch1 = xor i64 %ch1y, %n1
  %t1a = add i64 %d1, %s1a
  %t1 = add i64 %t1a, %ch1
  %e1 = add i64 %t1, %m0
  %s1b = call i64 @__xpatch_sha512_S1(i64 %e1)
  %ch0x = xor i64 %m1, %n0
  %ch0y = and i64 %ch0x, %e1
  %ch0 = xor i64 %ch0y, %n0
  %t0a = add i64 %d0, %s1b
  %t0 = add i64 %t0a, %ch0
  %r0 = insertelement <2 x i64> poison, i64 %t0, i32 0
  %r1 = insertelement <2 x i64> %r0, i64 %t1, i32 1
  ret <2 x i64> %r1
}

define internal <2 x i64> @__xpatch_sha512h2(<2 x i64> %d, <2 x i64> %n, <2 x i64> %m) {
  %d0 = extractelement <2 x i64> %d, i32 0
  %d1 = extractelement <2 x i64> %d, i32 1
  %n0 = extractelement <2 x i64> %n, i32 0
  %m0 = extractelement <2 x i64> %m, i32 0
  %m1 = extractelement <2 x i64> %m, i32 1
  %s0a = call i64 @__xpatch_sha512_S0(i64 %m0)
  %mj1a = and i64 %n0, %m1
  %mj1b = or i64 %n0, %m1
  %mj1c = and i64 %mj1b, %m0
  %mj1 = or i64 %mj1a, %mj1c
  %t1a = add i64 %d1, %s0a
  %t1 = add i64 %t1a, %mj1
  %s0b = call i64 @__xpatch_sha512_S0(i64 %t1)
  %mj0a = and i64 %t1, %m0
  %mj0b = or i64 %t1, %m0
  %mj0c = and i64 %mj0b, %m1
  %mj0 = or i64 %mj0a, %mj0c
  %t0a = add i64 %d0, %s0b
  %t0 = add i64 %t0a, %mj0
  %r0 = insertelement <2 x i64> poison, i64 %t0, i32 0
  %r1 = insertelement <2 x i64> %r0, i64 %t1, i32 1
  ret <2 x i64> %r1
}
