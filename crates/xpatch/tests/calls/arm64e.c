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

/* A table of pointers instead of distances. */
FUNCTION(pointer_switch,
	"adrp x8, Ltargets@PAGE\n add x8, x8, Ltargets@PAGEOFF\n and x9, x0, #1\n"
	"ldr x9, [x8, x9, lsl #3]\n br x9\n"
	"Leven: lsl x0, x0, #1\n ret\n Lodd: neg x0, x0\n ret\n");
__asm__(".section __DATA,__const\n.p2align 3\nLtargets: .quad Leven, Lodd\n.text\n");

/* `check` goes to 1 with an index in x0, or to 6. The cases are 3, 4 and 5. */
#define SWITCH(name, check, load, first, table) \
	FUNCTION(name, \
		"stp x29, x30, [sp, #-16]!\n adrp x8, L" #name "@PAGE\n add x8, x8, L" #name "@PAGEOFF\n" \
		check "1: adr x9, 1b\n " load " w10, [x8, x0]\n 2: add x9, x9, x10, lsl #2\n br x9\n" \
		"3: " first "\n 4: mov x0, #6\n b 7f\n 5: mov x0, #7\n b 7f\n" \
		"6: mov x0, #0\n 7: ldp x29, x30, [sp], #16\n ret\n"); \
	__asm__(".section __TEXT,__const\n.p2align 1\nL" #name ": " table "\n.p2align 2\n.text\n")

/* The table ends before the number that leads into the jump itself. */
SWITCH(small_switch, "cmp x0, #2\n b.ls 1f\n b 6f\n", "ldrb", "mov x0, #5\n b 7f",
	".byte (3b-1b)/4, (4b-1b)/4, (5b-1b)/4, (2b-1b)/4");

/* The second check is only true on one of the two ways to the jump. */
SWITCH(twice_checked_switch, "cmp x0, #2\n b.hi 6f\n cmp x0, #1\n b.ls 1f\n", "ldrb",
	"mov x0, #5\n b 7f", ".byte (3b-1b)/4, (4b-1b)/4, (5b-1b)/4, (2b-1b)/4");

/* The first case jumps back with an index that nothing compares. */
SWITCH(switch_in_loop, "cmp x0, #1\n b.hi 6f\n", "ldrb", "mov x0, #2\n b 1b",
	".byte (3b-1b)/4, (4b-1b)/4, (5b-1b)/4, 255");

/* The index counts bytes. The code also uses the address after the table. */
SWITCH(switch_by_offset,
	"adrp x11, Lafter@PAGE\n add x11, x11, Lafter@PAGEOFF\n cmp x0, #4\n b.ls 1f\n b 6f\n", "ldrh",
	"mov x0, #5\n b 7f",
	".short (3b-1b)/4, (4b-1b)/4, (5b-1b)/4\n Lafter: .short (2b-1b)/4, (2b-1b)/4");

/* The label looks like a second function. The code also uses all bits of v8, and saves it. */
FUNCTION(label_in_frame,
	"sub sp, sp, #32\n mov x9, sp\n str q8, [x9, #16]\n str x0, [sp]\n"
	"movi v8.2d, #0\n mov x1, #0\n"
	"_label_in_frame_loop: ldr x2, [sp]\n add x1, x1, x2\n sub x2, x2, #1\n str x2, [sp]\n"
	"cbnz x2, _label_in_frame_loop\n"
	"ins v8.d[1], x1\n mov x0, v8.d[1]\n fmov d8, d8\n"
	"ldr q8, [sp, #16]\n add sp, sp, #32\n ret\n");

/* The function that checks the stack keeps all registers. */
FUNCTION(checked_frame,
	"stp x29, x30, [sp, #-16]!\n mov x3, x0\n mov x9, #64\n bl ___chkstk_darwin\n"
	"adrp x17, ___chkstk_darwin@GOTPAGE\n ldr x16, [x17, ___chkstk_darwin@GOTPAGEOFF]\n blr x16\n"
	"sub sp, sp, #64\n str x3, [sp, #8]\n ldr x0, [sp, #8]\n"
	"add sp, sp, #64\n ldp x29, x30, [sp], #16\n ret\n");

/* A label in the middle is called like a function. */
FUNCTION(called_label,
	"stp x29, x30, [sp, #-16]!\n bl Ladd\n bl Ladd\n ldp x29, x30, [sp], #16\n ret\n"
	"Ladd: add x0, x0, x0, lsl #1\n add x0, x0, #1\n ret\n");

/* A copy of the stack pointer becomes the frame pointer. */
FUNCTION(copied_stack_pointer,
	"sub x9, sp, #32\n sub sp, sp, #64\n st1 {v8.4s, v9.4s}, [x9], #32\n"
	"stp x29, x30, [x9, #-48]!\n mov x29, x9\n stp x19, x20, [x9, #-16]\n"
	"mov x19, #7\n fmov d8, x0\n fmov x0, d8\n add x0, x0, x19\n"
	"mov x9, x29\n ldp x19, x20, [x9, #-16]\n ldp x29, x30, [x9], #16\n"
	"ld1 {v8.4s, v9.4s}, [x9]\n add sp, sp, #64\n ret\n");

/* Clang moved a comparison and the end of the function out of it. */
__asm__(".p2align 2\n_moved_compare: str x30, [sp, #-16]!\n cmp x0, #3\n ldr x30, [sp], #16\n ret\n"
	"_moved_end: ldp x20, x19, [sp, #16]\n add sp, sp, #32\n ret\n");
FUNCTION(moved_code,
	"stp x29, x30, [sp, #-32]!\n stp x20, x19, [sp, #16]\n mov x19, #7\n"
	"bl _moved_compare\n b.gt 1f\n bl _add_after\n"
	"1: ldp x29, x30, [sp]\n mov x4, x30\n bl _moved_end\n mov x30, x4\n b _add_after\n");
__asm__(".p2align 2\n_add_after: stp x29, x30, [sp, #-16]!\n add x0, x0, #10\n"
	"ldp x29, x30, [sp], #16\n ret\n");
#else
long moved_code(long n) { return n > 3 ? n + 10 : n + 20; }
long copied_stack_pointer(long n) { return n + 7; }
long called_label(long n) { return (n * 3 + 1) * 3 + 1; }
long checked_switch(int i) { return i == 1 ? 20 : i == 2 ? 30 : 10; }
long load_signed(const long *p) { return *p; }
static long squares(long n, long sum) { return n ? squares(n - 1, sum + n * n) : sum; }
long sum_squares_after(long n) { return squares(n + 1, 0); }
long sum_squares(long n) { return squares(n, 0); }
long add_squares(long n, long sum) { return squares(n, sum); }
long pointer_switch(long n) { return n & 1 ? -n : n * 2; }
long small_switch(unsigned long n) { return n < 3 ? n + 5 : 0; }
long twice_checked_switch(unsigned long n) { return n < 3 ? n + 5 : 0; }
long switch_in_loop(unsigned long n) { return n < 2 ? 7 - n : 0; }
long switch_by_offset(unsigned long n) { return n < 5 ? n / 2 + 5 : 0; }
long label_in_frame(long n) { return n * (n + 1) / 2; }
long checked_frame(long n) { return n; }
#endif
