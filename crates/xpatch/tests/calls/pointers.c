#include "libc.h"
#include "signatures.h"

static three shift(three x, long double by) { return (three){ x.a + by, x.b + by, x.c + by }; }
three shift_with_native(three x) { return native_apply(shift, x); }
three apply(shifter *f, three x) { return f(x, 0.5L); }
three apply_picked(three x) { return native_pick(1)(x, 2.0L); }

static long double visit(three x, void *sum)
{
	*(double *)sum += x.b;
	return x.a + x.c;
}
double run_walk(walk *w)
{
	double sum = 0;
	long n = w(visit, &sum);
	if (n != 3) stop(1);
	return sum;
}

void log_values(logger *log, void *out)
{
	log(out, "%d %s %.2f %ld %c %Lf %x %d %d %.1f\n", 1, "two", 3.5, 4L, '5', 6.5L, 7, 8, 9, 10.5);
}

static void own_logger(void *out, const char *format, ...)
{
	va_list args;
	va_start(args, format);
	native_vlog(out, format, args);
	va_end(args);
}
void log_with_native(void *out) { native_log(own_logger, out); }

int count_formatted(int x) { return native_count("%d %f %s %d %d %d %d", x, 1.5, "x", 2, 3, 4, 5); }

long double sum_array(const long double *v, size_t n)
{
	long double r = 0;
	for (size_t i = 0; i < n; i++) r += v[i];
	return r;
}

void double_all(size_t n, measure_t *v)
{
	for (size_t i = 0; i < n; i++) {
		v[i].value = v[i].value + v[i].value;
		v[i].unit++;
	}
}

long double split_number(long double x)
{
	long double whole, parts[3];
	long double fraction = modfl(x, &whole);
	native_fill(3, parts);
	return whole * 100 + fraction + sum_array(parts, 3);
}
