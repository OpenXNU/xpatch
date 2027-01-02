#include <stdlib.h>
#include "signatures.h"
#include <stdio.h>
#include <string.h>

/* Translated code does not call it. */
void __chkstk_darwin(void) { abort(); }

three native_apply(shifter *f, three x) { return f(x, 1.5L); }

static three scale_by(three x, long double by) { return (three){ x.a * by, x.b * by, x.c * by }; }
static three swap(three x, long double by) { return (three){ x.c, x.b + by, x.a }; }
shifter *native_pick(int i) { return i ? swap : scale_by; }

static long walk_three(visitor *visit, void *data)
{
	long n = 0;
	for (int i = 0; i < 3; i++) n += visit((three){ i, i * 2, 1 - i }, data) == 1;
	return n;
}

static void print_log(void *out, const char *format, ...)
{
	va_list args;
	va_start(args, format);
	native_vlog(out, format, args);
	va_end(args);
}
void native_vlog(void *out, const char *format, va_list args) { vfprintf(out, format, args); }
void native_log(logger *log, void *out)
{
	log(out, "%s %d %d %d %d %.1f %Lf %ld\n", "log", 1, 2, 3, 4, 5.5, 6.5L, 7L);
}

int native_count(const char *format, ...)
{
	char text[100];
	va_list args;
	va_start(args, format);
	int n = vsnprintf(text, sizeof text, format, args);
	va_end(args);
	return n * 100 + text[n - 1];
}

void native_fill(size_t n, long double *v)
{
	for (size_t i = 0; i < n; i++) v[i] = i + 0.25L;
}

#define F(name) ((__typeof__(name) *)find(#name))

void run_types(void *(*find)(const char *), FILE *out)
{
	three x = { 1, 2, 3 };
	three results[] = { F(shift_with_native)(x), F(apply)(scale_by, x), F(apply_picked)(x) };
	for (int i = 0; i < 3; i++) fprintf(out, "%f %f %f ", results[i].a, results[i].b, results[i].c);
	fprintf(out, "%f\n", F(run_walk)(walk_three));
	F(log_values)(print_log, out);
	F(log_with_native)(out);
	fprintf(out, "%d ", F(count_formatted)(1234));
	long double v[] = { 1.5L, 2.5L, 4 };
	measure_t m[] = { { 1.5L, 1 }, { 2.5L, 2 } };
	F(double_all)(2, m);
	fprintf(out, "%Lf %Lf %d ", F(sum_array)(v, 3), m[1].value, m[1].unit);
	fprintf(out, "%Lf\n", F(split_number)(12.75L));
	double tiny = F(rounding_width)(1, 3), restored = F(restored_environment)(1, 3);
	fprintf(out, "%a %a %d ", tiny, restored, F(raised_flags)(1e200, 1e200));
	fprintf(out, "%d %d\n", F(raised_flags)(0.1, 0.1), F(raised_flags)(2, 2));
	long value = 77;
	for (int i = 0; i < 4; i++) {
		fprintf(out, "%ld %ld ", F(checked_switch)(i), F(small_switch)(i));
		fprintf(out, "%ld %ld ", F(twice_checked_switch)(i), F(switch_in_loop)(i));
		fprintf(out, "%ld ", F(switch_by_offset)(2 * i));
	}
	for (long i = 0; i < 4; i++)
		fprintf(out, "%ld %ld %ld ", F(sum_squares_after)(i), F(sum_squares)(i), F(add_squares)(i, 7));
	for (long i = 1; i < 5; i++)
		fprintf(out, "%ld %ld %ld ", F(pointer_switch)(i), F(label_in_frame)(i), F(checked_frame)(i));
	fprintf(out, "%ld %ld ", F(called_label)(5), F(copied_stack_pointer)(5));
	fprintf(out, "%ld %ld ", F(moved_code)(3), F(moved_code)(4));
	fprintf(out, "%ld\n", F(load_signed)(&value));
}
