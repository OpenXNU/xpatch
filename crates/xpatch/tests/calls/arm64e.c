#include "signatures.h"

#ifdef __aarch64__
#define FUNCTION(name, body) \
	__asm__(".text\n.globl _" #name "\n.p2align 2\n_" #name ":\n.cfi_startproc\n" body ".cfi_endproc\n")

/* The number after the table also leads into the function, only the comparison gives the length. */
FUNCTION(checked_switch,
	"mov w16, w0\n cmp x16, #2\n csel x16, x16, xzr, ls\n"
	"adrp x17, Ltable@PAGE\n add x17, x17, Ltable@PAGEOFF\n ldrsw x16, [x17, x16, lsl #2]\n"
	"Lbase: adr x17, Lbase\n add x16, x17, x16\n br x16\n"
	"Lten: mov x0, #10\n ret\n Ltwenty: mov x0, #20\n ret\n Lthirty: mov x0, #30\n ret\n");
__asm__(".section __TEXT,__const\n.p2align 2\n"
	"Ltable: .long Lten-Lbase, Ltwenty-Lbase, Lthirty-Lbase, 0\n.text\n");

FUNCTION(load_signed,
	".long 0xd503237f\n stp x29, x30, [sp, #-16]!\n"
	"mov x16, x0\n .long 0xdac10a30\n" /* pacda x16, x17 */
	".long 0xdac11a30\n mov x17, x16\n .long 0xdac147f1\n" /* autda x16, x17; xpacd x17 */
	"cmp x16, x17\n b.eq 1f\n brk #0xc472\n"
	"1: eor x17, x16, x16, lsl #1\n tbz x17, #62, 2f\n brk #0xc472\n"
	"2: ldr x0, [x16]\n ldp x29, x30, [sp], #16\n .long 0xd65f0fff\n"); /* retab */

/* The first function runs into the second one, and the third one jumps into the middle of it. */
FUNCTION(sum_squares_after, "add x0, x0, #1\n");
FUNCTION(sum_squares,
	"mov x1, #0\n Lnext_square: cbz x0, Lsum\n madd x1, x0, x0, x1\n sub x0, x0, #1\n"
	"b Lnext_square\n Lsum: mov x0, x1\n ret\n");
FUNCTION(add_squares, "cbnz x0, Lnext_square\n b Lsum\n");
#else
long checked_switch(int i) { return i == 1 ? 20 : i == 2 ? 30 : 10; }
long load_signed(const long *p) { return *p; }
static long squares(long n, long sum) { return n ? squares(n - 1, sum + n * n) : sum; }
long sum_squares_after(long n) { return squares(n + 1, 0); }
long sum_squares(long n) { return squares(n, 0); }
long add_squares(long n, long sum) { return squares(n, sum); }
#endif
