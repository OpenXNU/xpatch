#include <stdarg.h>
#include <stddef.h>
#include "xpatch.h"

typedef struct { double a, b, c; } three;
typedef struct { long v[5]; } five;
typedef struct { long double value; int unit; } measure_t;
struct outer { char tag; measure_t items[2]; const long double grid[2][2]; const char *text; };
typedef struct { long double re, im; } point_t;
typedef long unary(long);
typedef long ten_args(long, long, long, long, long, long, long, long, long, long);
typedef three shifter(three, long double);
typedef long double visitor(three, void *);
typedef long walk(visitor *, void *);
typedef void logger(void *, const char *, ...);
typedef double mixed_args(long, long, long, long, long, long, long, long, double, double);

extern int counter;
int next_counter(void);
const char *name(unsigned i);
long jump_tables(unsigned k, long v);
long call_table(unsigned i, long x);
unary *get_function(int i);
double call_mixed(mixed_args *f, long k);
long call_ten(ten_args *f, long x);
three pass_three(int i, three x);
five return_five(int i, long x);
void sort(int *v, size_t n);
long recursive_array(long n, long depth);
long arrays_in_loop(long n);
long aligned_array(long n);
long array_of_known_size(long x);
int different_call_sites(void);
long masked_indexes(unsigned long k, long v);
long many_calls(long n);
int format(char *out, size_t n, int a, double b, const char *c, long d, float e);
int own_variadic(char *out, size_t n);
int print_to(char *out, size_t n, const char *f, ...) __attribute__((format(printf, 3, 4)));
int print_list(char *out, size_t n, const char *f, va_list args) __attribute__((format(printf, 3, 0)));
int scan(const char *text, const char *f, ...) __attribute__((format(scanf, 2, 3)));
int print_long_double(char *out, size_t n, long double x);
long double scan_long_double(const char *text);
int count_words(const char *first, ...) __attribute__((sentinel));
long sum_integers(int count, ...) INTEGER_ARGS;
int create(const char *path, int flags, int mode);
long double long_double(long double x, double y);
long double call_long_double(long double a, long double b);
long argument_address(long a, long b, long c, long d, long e, long f, long g, long h, long i, long j);
long stop_if_negative(long x);
extern _Thread_local int thread_counter;
long count_in_thread(long n);
long read_shared(void);
const char *next_word(void);
measure_t scale(measure_t x, int k);
struct outer nested_long_double(struct outer x, long double y);
long double _Complex swap_parts(long double _Complex x);
long double call_measure(measure_t x);
three shift_with_native(three x);
three apply(shifter *f, three x);
three apply_picked(three x);
double run_walk(walk *w);
void log_values(logger *log, void *out);
void log_with_native(void *out);
int count_formatted(int x);
long double sum_array(const long double *v ARRAY(n), size_t n);
void double_all(size_t n, measure_t *v ARRAY(n));
long double split_number(long double x);

three native_apply(shifter *f, three x);
shifter *native_pick(int i);
void native_vlog(void *out, const char *format, va_list args) __attribute__((format(printf, 2, 0)));
void native_log(logger *log, void *out);
int native_count(const char *format, ...) __attribute__((format(printf, 1, 2)));
void native_fill(size_t n, long double *v ARRAY(n));
long checked_switch(int i);
long run_code(const unsigned char *code, long n);
long load_signed(const long *p);
double rounding_width(double a, double b);
int raised_flags(double a, double b);
double restored_environment(double a, double b);
long triple(long x);
long sum_and_clear(void *p, long n);
_Noreturn void stop(int code);
extern _Thread_local long shared;
point_t native_point(point_t p, measure_t m);
long double native_long_double(int a, long double b, long double c, long double d, long double e,
                               long double f, long double g, long double h, long double i,
                               long double j);
