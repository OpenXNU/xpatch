#include "libc.h"
#include "signatures.h"

#define NOINLINE __attribute__((noinline))

int counter = 5;
__attribute__((constructor)) static void add_to_counter(void) { counter += 42; }
int next_counter(void) { return ++counter; }

static const char *const names[] = { "zero", "one", "two", "three" };
const char *name(unsigned i) { return names[i % 4]; }

long jump_tables(unsigned k, long v)
{
	long r = 0;
	for (int i = 0; i < 3; i++) {
		switch (k) {
		case 0: r = r * 3 + triple(v ^ 0); break;
		case 1: r = r * 4 + triple(v ^ 7); break;
		case 2: r = r * 5 + triple(v ^ 14); break;
		case 3: r = r * 6 + triple(v ^ 21); break;
		case 4: r = r * 7 + triple(v ^ 28); break;
		case 5: r = r * 8 + triple(v ^ 35); break;
		case 6: r = r * 9 + triple(v ^ 42); break;
		case 7: r = r * 10 + triple(v ^ 49); break;
		case 8: r = r * 11 + triple(v ^ 56); break;
		case 9: r = r * 12 + triple(v ^ 63); break;
		case 10: r = r * 13 + triple(v ^ 70); break;
		case 11: r = r * 14 + triple(v ^ 77); break;
		default: r += 1;
		}
		switch ((unsigned)r % 14) {
		case 0: r += 1; break;
		case 1: r += 2; break;
		case 2: r += 5; break;
		case 3: r += 10; break;
		case 4: r += 17; break;
		case 5: r += 26; break;
		case 6: r += 37; break;
		case 7: r += 50; break;
		case 8: r += 65; break;
		case 9: r += 82; break;
		case 10: r += 101; break;
		default: r ^= 5;
		}
		k = (k + r) & 15;
	}
	return r;
}

static long add_one(long x) { return x + 1; }
static long twice(long x) { return x * 2; }
static long call_triple(long x) { return triple(x) - 5; }
static unary *const functions[] = { add_one, twice, triple, call_triple };
long call_table(unsigned i, long x) { return functions[i % 4](x) + 1; }
unary *get_function(int i) { return i == 0 ? add_one : i == 1 ? triple : call_triple; }

double call_mixed(mixed_args *f, long k) { return f(1, 2, 3, 4, 5, 6, k, 8, 0.5, 0.25); }
long call_ten(ten_args *f, long x) { return f(1, 2, 3, 4, 5, 6, 7, 8, x, x * 3); }

static NOINLINE three rotate(three x) { return (three){ x.c, x.a, x.b }; }
static NOINLINE three stretch(three x) { return (three){ x.a * 2, x.b * 3, x.c * 4 }; }
static three (*volatile const with_three[])(three) = { rotate, stretch };
three pass_three(int i, three x) { return with_three[i & 1](x); }

static NOINLINE five count(long x) { return (five){ { x, x + 1, x + 2, x + 3, x + 4 } }; }
static NOINLINE five alternate(long x) { return (five){ { -x, x, -x, x, 7 } }; }
static five (*volatile const with_five[])(long) = { count, alternate };
five return_five(int i, long x) { return with_five[i & 1](x); }

static int compare(const void *a, const void *b)
{
	int x = *(const int *)a, y = *(const int *)b;
	return x < y ? -1 : x > y;
}
void sort(int *v, size_t n) { qsort(v, n, sizeof *v, compare); }

NOINLINE long recursive_array(long n, long depth)
{
	long a[n];
	for (long i = 0; i < n; i++) a[i] = i + depth;
	long r = sum_and_clear(a, n);
	if (depth) r += recursive_array(n + 1, depth - 1);
	for (long i = 0; i < n; i++) r += a[i];
	return r;
}

long arrays_in_loop(long n)
{
	long r = 0;
	for (long i = 1; i < n; i++) {
		char bytes[i * 8];
		for (long k = 0; k < i * 8; k++) bytes[k] = (char)k;
		r += sum_and_clear(bytes, i);
		{
			long words[i];
			for (long k = 0; k < i; k++) words[k] = k;
			r += sum_and_clear(words, i) + words[i - 1];
		}
		r += bytes[i * 8 - 1];
	}
	return r;
}

long array_of_known_size(long x)
{
	long n = 8, r = 0;
	for (long i = 0; i < x; i++) {
		long a[n];
		for (long k = 0; k < n; k++) a[k] = k * i;
		r += sum_and_clear(a, n) + a[n - 1];
	}
	return r;
}

static NOINLINE long call_site(void) { return (long)__builtin_return_address(0); }
int different_call_sites(void)
{
	long first = call_site(), second = call_site();
	return second > first && second - first < 4096;
}

long aligned_array(long n)
{
	_Alignas(64) long a[16];
	for (int k = 0; k < 16; k++) a[k] = n + k;
	return sum_and_clear(a, 16) + a[15] + ((unsigned long)a & 63);
}

long masked_indexes(unsigned long k, long v)
{
	unsigned char bytes[16] = { 0 };
	unsigned words[8] = { 0 };
	long small[4] = { v, k, 3, 4 };
	double sums[4] = { 1.5, 2.5, 0, 0 };
	for (unsigned i = 0; i < 40; i++) {
		bytes[(k + i) & 15] = (unsigned char)(v ^ i);
		words[(i * 5) & 7] = i + (unsigned)k;
		long *from = v & 1 ? small : small + 1;
		v += from[(k >> i) & 1] + bytes[(v + i) & 15 & (i + 15)];
		sums[(v + i) & 3] += sums[i & 3];
		if ((k & 63) < 4) small[k & 63] ^= v;
		small[(k * i) & 3] += words[v & 7];
	}
	return v + (long)sums[0] + (long)sums[3] + small[1] + words[7];
}

long many_calls(long n)
{
	long r = 0;
	for (long i = 0; i < n; i++) r += triple(i) & 1;
	return r;
}

int format(char *out, size_t n, int a, double b, const char *c, long d, float e)
{
	return snprintf(out, n, "%d|%.3f|%s|%ld|%.2f|%c|%d|%d|%.1f", a, b, c, d, e, 'z', 7, 8, b * 2);
}

static NOINLINE int print(char *out, size_t n, const char *f, ...)
{
	va_list args;
	va_start(args, f);
	int r = vsnprintf(out, n, f, args);
	va_end(args);
	return r;
}
int own_variadic(char *out, size_t n) { return print(out, n, "<%d %.2f %s>", -4, 1.25, "xy"); }


int print_list(char *out, size_t n, const char *f, va_list args) { return vsnprintf(out, n, f, args); }

int print_to(char *out, size_t n, const char *f, ...)
{
	va_list args;
	va_start(args, f);
	int r = print_list(out, n, f, args);
	va_end(args);
	return r;
}

int print_object_list(char *out, size_t n, void *f, va_list args) { return vsnprintf(out, n, f, args); }

int print_object(char *out, size_t n, void *f, ...)
{
	va_list args;
	va_start(args, f);
	int r = native_print_object(out, n, f, args);
	va_end(args);
	return r;
}

int scan(const char *text, const char *f, ...)
{
	va_list args;
	va_start(args, f);
	int r = vsscanf(text, f, args);
	va_end(args);
	return r;
}

int print_long_double(char *out, size_t n, long double x)
{
	return snprintf(out, n, "%8.3Lf|%s|%%Lf|%*Le", x, "Lf", 12, x * 2);
}

long double scan_long_double(const char *text)
{
	long double x = 0, y = 0;
	char word[8] = "";
	int n = sscanf(text, "%Lf%7[%Lf]%Lg", &x, word, &y);
	if (n != 3 || word[1] != 'L') stop(n);
	return x + y;
}

int count_words(const char *first, ...)
{
	va_list args;
	int n = 0;
	va_start(args, first);
	for (const char *word = first; word; word = va_arg(args, const char *)) n += word[0];
	va_end(args);
	return n;
}

long sum_integers(int count, ...)
{
	va_list args;
	long r = 0;
	va_start(args, count);
	for (int i = 0; i < count; i++) r = r * 10 + (i % 2 ? va_arg(args, int) : va_arg(args, long));
	va_end(args);
	return r;
}

int create(const char *path, int flags, int mode) { return open(path, flags, mode); }

long double long_double(long double x, double y) { return x * 3 + y; }
long double call_long_double(long double a, long double b)
{
	return sqrtl(a) + native_long_double(1, a, b, 3, 4, 5, 6, 7, 8, b);
}

long argument_address(long a, long b, long c, long d, long e, long f, long g, long h, long i, long j)
{
	long *volatile p = &j;
	*p += 5;
	return sum_and_clear(&i, 1) + a + i * 10 + j * 100;
}

long run_code(const unsigned char *code, long n)
{
	long a = 1, b = 2, c = 0;
	for (long i = 0; i < n; i++) {
		switch (code[i]) {
		case 0: a += b; break;
		case 1: b ^= a; break;
		case 2: a = a * 3 + 1; break;
		case 3: c += a & 255; break;
		case 4: b = b >> 1 | 1; break;
		case 5: if (a & 1) c++; break;
		case 6: a ^= c; break;
		}
	}
	return a ^ b ^ c;
}

long stop_if_negative(long x)
{
	if (x < 0) stop((int)x);
	return x + 1;
}

measure_t scale(measure_t x, int k)
{
	x.value = x.value * 3;
	x.unit += k;
	return x;
}

struct outer nested_long_double(struct outer x, long double y)
{
	struct outer r = { x.tag + 1, { x.items[1], x.items[0] },
	                   { { x.grid[1][1], x.grid[1][0] }, { x.grid[0][1], y } }, x.text + 1 };
	return r;
}

long double _Complex swap_parts(long double _Complex x)
{
	return __builtin_complex(__imag__ x + 1, __real__ x);
}

long double call_measure(measure_t x)
{
	point_t p = native_point((point_t){ x.value, 2 }, x);
	return p.re * 10 + p.im;
}

static __attribute__((noinline)) void jump_back(long *place, long code)
{
	volatile long overwritten[40];
	for (int i = 0; i < 40; i++) overwritten[i] = code;
	longjmp(place, (int)overwritten[39]);
}

long retry(long n)
{
	long place[64];
	volatile long sum = 0;
	long kept = triple(n);
	long code = setjmp(place);
	sum += code + 1;
	if (code < n) jump_back(place, code + 1);
	return sum * 1000 + kept;
}
