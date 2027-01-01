#include "types.h"

static char problem;

SWIFT long add(long amount, SELF struct counter *self, ERROR void **error)
{
	if (amount < 0) {
		*error = &problem;
		return 0;
	}
	return self->value += amount;
}

SWIFT struct integers integers(long first)
{
	return (struct integers){ first, first * 2, first * 3, first * 4 };
}

SWIFT struct numbers numbers(double first)
{
	return (struct numbers){ first, first * 2, first * 3, first * 4 };
}

SWIFT struct large large(long first)
{
	return (struct large){ { first, 2, 3, 4, 5, first * 6 } };
}

SWIFT long ten(long a, long b, long c, long d, long e, long f, long g, long h, long i, long j)
{
	return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h + 9 * i + 10 * j;
}

SWIFT long call_native(long x, SELF struct counter *self, ERROR void **error)
{
	struct integers r = native(x, self, error);
	return *error ? -1 : r.a + 2 * r.b + 3 * r.c + 4 * r.d;
}

SWIFT long small(long a, long b, long c, long d, long e, long f, long g, long h, char i, int j,
		 short k, char l, long m, char n)
{
	return a + b + c + d + e + f + g + h + 2 * i + 3 * j + 4 * k + 5 * l + 6 * m + 7 * n;
}

SWIFT long call_small(__typeof__(small) *function)
{
	long first = native_small(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14);
	return first + function(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14);
}

/* The compiler stores both constants with one instruction. */
SWIFT long call_pair(int x)
{
	return native_pair(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11) +
	       native_pair(1, 2, 3, 4, 5, 6, 7, 8, x, x + 1, 11);
}

/* The runtime of Swift has variants of these functions for other registers on arm64. */
long keep(struct counter *object)
{
	register struct counter *in_x19 __asm__("x19") = object;
	register long kept __asm__("x9") = 100;
	__asm__ volatile("bl _swift_retain_x19\n"
			 "bl _swift_retain_x19\n"
			 "bl _swift_release_x19"
			 : "+r"(kept), "+r"(in_x19) : : "x0", "lr", "memory");
	return in_x19->value + kept;
}

/* Those of Objective-C can change the same registers as other functions. */
long keep_objc(struct counter *object)
{
	register struct counter *in_x0 __asm__("x0");
	register struct counter *in_x21 __asm__("x21") = object;
	__asm__ volatile("bl _objc_retain_x21\n"
			 "bl _objc_retain_x0\n"
			 "mov x8, x0\n"
			 "bl _objc_release_x8"
			 : "=r"(in_x0), "+r"(in_x21) : : "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8",
			   "x9", "x10", "x11", "x12", "x13", "x14", "x15", "x16", "x17", "lr", "cc", "memory");
	return in_x21->value;
}

struct counter *swift_release(struct counter *object);
void drop(struct counter **object) { swift_release(*object); }

static ASYNC void add_next(long left, CONTEXT struct context *context)
{
	context->sum += left;
	return add_all(left - 1, context);
}

ASYNC void add_all(long left, CONTEXT struct context *context)
{
	if (left == 0) return context->resume(context->sum, context);
	return native_step(left, context->sum, add_next, context);
}

ASYNC void nine(NINE, CONTEXT struct context *context)
{
	return context->resume(a + b + c + d + e + f + 2 * g + 3 * h + 4 * i, context);
}

ASYNC void seven(SEVEN, CONTEXT struct context *context) { return context->resume(a, context); }
ASYNC void eight(SEVEN, long h, CONTEXT struct context *context)
{
	return context->resume(b, context);
}
ASYNC void eleven(SEVEN, long h, int i, int j, long k, CONTEXT struct context *context)
{
	return context->resume(c + i, context);
}

ASYNC void pass_nine(__typeof__(nine) *function, CONTEXT struct context *context)
{
	return function(1, 2, 3, 4, 5, 6, 7, 8, 9, context);
}

__attribute__((used)) static SWIFT long default_implementation(long x, SELF struct counter *self)
{
	return x * self->value;
}

/* The descriptor of a protocol with one requirement, its name in a reference to the type, and
 * the list of async functions. */
__asm__(".section __TEXT,__const\n"
	".p2align 2\n"
	"name: .asciz \"Shape\"\n"
	".p2align 2\n"
	".globl _$s7Library5ShapeMp\n"
	"_$s7Library5ShapeMp:\n"
	".long 0x10043, 0, name - . , 0, 1, 0\n"
	".long 0x11, _default_implementation - .\n"
	".section __TEXT,__swift5_typeref\n"
	".globl _$s7Library4name\n"
	"_$s7Library4name:\n"
	".byte 1\n"
	".long _$s7Library5ShapeMp - .\n"
	".asciz \"_p\"\n"
	".section __TEXT,__swift5_protos,regular,no_dead_strip\n"
	".p2align 2\n"
	".long _$s7Library5ShapeMp - .\n"
	".section __TEXT,__swift_as_entry,coalesced,no_dead_strip\n"
	".p2align 2\n"
	".long _$s7Library6addallyySiYaF - .\n"
	".long _$s7Library4nineyySi_S7is4Int8VtYaF - .\n"
	".long _$s7Library8passnineyyyySi_S7is4Int8VtYaXEYaF - .\n"
	".long _$s7Library5sevenyySi_S6itYaF - .\n"
	".long _$s7Library5eightyySi_S7itYaF - .\n"
	".long _$s7Library6elevenyySi_S7is5Int32VACSitYaF - .\n"
	".long _add_next - .\n"
	".subsections_via_symbols\n");
