#include "macho_loader.h"
#include "types.h"

enum { REQUIREMENT_OFFSET = 28 };

#define CHECK(condition) \
	do { \
		if (!(condition)) { \
			fprintf(stderr, "line %d: %s\n", __LINE__, #condition); \
			return 1; \
		} \
	} while (0)
#define FIND(function, name) __typeof__(function) *p_##function = find_symbol(image, "$s7Library" name)

static char native_problem;

SWIFT struct integers native(long x, SELF struct counter *self, ERROR void **error)
{
	if (x == 0) *error = &native_problem;
	return (struct integers){ x, self->value, x + 1, x + 2 };
}

SWIFT long native_small(long a, long b, long c, long d, long e, long f, long g, long h, long i,
			long j, long k, long l, long m, long n)
{
	return a + b + c + d + e + f + g + h + 2 * (char)i + 3 * (int)j + 4 * (short)k +
	       5 * (char)l + 6 * m + 7 * (char)n;
}

SWIFT long native_pair(long a, long b, long c, long d, long e, long f, long g, long h, long i,
		       long j, long k)
{
	return a + b + c + d + e + f + g + h + 2 * (int)i + 3 * (int)j + 4 * k;
}

struct counter *swift_retain(struct counter *object)
{
	object->value += 10;
	return object;
}

void swift_release(struct counter *object) { object->value -= 3; }

struct counter *objc_retain(struct counter *object)
{
	object->value += 100;
	return object;
}

void objc_release(struct counter *object) { object->value -= 30; }

static long result;

ASYNC void native_step(long left, long sum, __typeof__(add_all) *next,
		       CONTEXT struct context *context)
{
	return next(sum == context->sum ? left : 0, context);
}

static ASYNC void finish(long value, CONTEXT struct context *context) { result = value; }

static ASYNC void native_nine(NINE, CONTEXT struct context *context)
{
	return context->resume(a + b + c + d + e + f + 2 * g + 3 * h + 4 * i, context);
}

static const char *follow(const char *p)
{
	int distance;
	memcpy(&distance, p, sizeof(distance));
	return p + distance;
}

int main(int argc, char **argv)
{
	if (argc != 2) return 2;
	struct image image = load_image(argv[1]);
	FIND(add, "3add");
	FIND(integers, "8integers");
	FIND(numbers, "7numbers");
	FIND(large, "5large");
	FIND(ten, "3ten");
	FIND(call_native, "4call");

	struct counter counter = { 40 };
	void *error = NULL;
	CHECK(p_add(2, &counter, &error) == 42 && !error);
	p_add(-1, &counter, &error);
	CHECK(error && counter.value == 42);

	struct integers i = p_integers(5);
	CHECK(i.a == 5 && i.b == 10 && i.c == 15 && i.d == 20);
	struct numbers n = p_numbers(0.5);
	CHECK(n.a == 0.5 && n.b == 1 && n.c == 1.5 && n.d == 2);
	struct large l = p_large(7);
	CHECK(l.values[0] == 7 && l.values[4] == 5 && l.values[5] == 42);
	CHECK(p_ten(1, 2, 3, 4, 5, 6, 7, 8, 9, 10) == 385);

	error = NULL;
	CHECK(p_call_native(3, &counter, &error) == 3 + 2 * 42 + 3 * 4 + 4 * 5 && !error);
	CHECK(p_call_native(0, &counter, &error) == -1 && error == &native_problem);

	enum { SMALL = 36 + 2 * 9 + 3 * 10 + 4 * 11 + 5 * 12 + 6 * 13 + 7 * 14 };
	FIND(small, "5small");
	FIND(call_small, "9callsmall");
	FIND(call_pair, "8callpair");
	CHECK(p_call_pair(9) == 2 * 128);
	CHECK(p_small(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14) == SMALL);
	CHECK(p_call_small((void *)native_small) == 2 * SMALL && p_call_small(p_small) == 2 * SMALL);

	FIND(keep, "4keep");
	struct counter object = { 0 };
	CHECK(p_keep(&object) == 117 && object.value == 17);
	FIND(keep_objc, "9keep_objc");
	CHECK(p_keep_objc(&object) == 187);
	object.value = 17;

	/* The register for errors is one that C functions have to save. */
	FIND(drop, "4drop");
	struct counter *dropped = &object;
	register long saved __asm__("r12") = 42;
	__asm__ volatile("callq *%1" : "+r"(saved) : "r"(p_drop), "D"(&dropped)
			 : "rax", "rcx", "rdx", "rsi", "r8", "r9", "r10", "r11", "memory");
	CHECK(saved == 42);

	FIND(add_all, "6addallyySiYaF");
	FIND(nine, "4nineyySi_S7is4Int8VtYaF");
	FIND(pass_nine, "8passnineyyyySi_S7is4Int8VtYaXEYaF");
	struct context context = { finish };
	enum { STEPS = 1000000 };
	p_add_all(STEPS, &context);
	CHECK(result == (long)STEPS * (STEPS + 1) / 2);
	p_nine(1, 2, 3, 4, 5, 6, 7, 8, 9, &context);
	CHECK(result == 95);
	p_pass_nine(native_nine, &context);
	p_pass_nine(p_nine, &context);
	CHECK(result == 95);

	FIND(seven, "5sevenyySi_S6itYaF");
	FIND(eight, "5eightyySi_S7itYaF");
	FIND(eleven, "6elevenyySi_S7is5Int32VACSitYaF");
	/* Any wrong size would move the stack each time. */
	for (long k = 0; k < STEPS; k++) {
		p_seven(k, 2, 3, 4, 5, 6, 7, &context);
		CHECK(result == k);
		p_eight(1, k, 3, 4, 5, 6, 7, 8, &context);
		CHECK(result == k);
		p_eleven(1, 2, k, 4, 5, 6, 7, 8, 9, 10, 11, &context);
		CHECK(result == k + 9);
	}

	const char *protocol = find_symbol(image, "$s7Library5ShapeMp");
	const char *name = find_symbol(image, "$s7Library4name");
	CHECK(follow(name + 1) == protocol);
	SWIFT long (*implementation)(long, SELF struct counter *) =
		(void *)follow(protocol + REQUIREMENT_OFFSET);
	CHECK(implementation(3, &counter) == 126);
	return 0;
}
