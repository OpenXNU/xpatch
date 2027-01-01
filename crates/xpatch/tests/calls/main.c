/* Runs the translated library and a native build of the same code, and compares the output. */
#include "macho_loader.h"
#include "signatures.h"
#include <pthread.h>
#include <setjmp.h>
#include <sys/stat.h>

void run_types(void *(*find)(const char *), FILE *out);

static struct image image;
static void *native;
static jmp_buf stopped;

long triple(long x) { return x * 3 + 1; }

long sum_and_clear(void *p, long n)
{
	long r = 0, *a = p;
	for (long i = 0; i < n; i++) r += a[i] & 0xffff;
	a[0] = 0;
	return r;
}

long double native_long_double(int a, long double b, long double c, long double d, long double e,
                               long double f, long double g, long double h, long double i,
                               long double j)
{
	return a + b + c * 2 + d * 3 + e + f + g + h + i + j * 10;
}

_Thread_local long shared = 40;

point_t native_point(point_t p, measure_t m) { return (point_t){ p.im + m.value, p.re + m.unit }; }

_Noreturn void stop(int code) { longjmp(stopped, -code); }

static double mixed(long a, long b, long c, long d, long e, long f, long g, long h, double x, double y)
{
	return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h + x + y;
}

static long ten(long a, long b, long c, long d, long e, long f, long g, long h, long i, long j)
{
	return a + b + c + d + e + f + g * 2 + h * 3 + i * 4 + j * 5;
}

static void *find(int translated, const char *name)
{
	return translated ? find_symbol(image, name) : dlsym(native, name);
}

static void *find_native(const char *name) { return find(0, name); }
static void *find_translated(const char *name) { return find(1, name); }

#define F(name) ((__typeof__(name) *)find(translated, #name))

static void run_pointers(int translated, FILE *out)
{
	for (unsigned k = 0; k < 16; k++)
		for (long v = -3; v < 9; v++) fprintf(out, "%ld ", F(jump_tables)(k, v));
	unsigned char code[64];
	for (int i = 0; i < 64; i++) code[i] = i % 9 == 8 ? 200 : (i * i + i / 9) % 8;
	for (long n = 0; n <= 64; n++) fprintf(out, "%ld ", F(run_code)(code, n));
	for (unsigned i = 0; i < 4; i++) fprintf(out, "%s %ld\n", F(name)(i), F(call_table)(i, 5));
	for (int i = 0; i < 3; i++) fprintf(out, "%ld ", F(get_function)(i)(9));
	fprintf(out, "%d ", F(get_function)(1) == triple);
	fprintf(out, "%f %ld\n", F(call_mixed)(mixed, 9), F(call_ten)(ten, 10));
	for (int i = 0; i < 2; i++) {
		three t = F(pass_three)(i, (three){ 1, 2, 3 });
		five f = F(return_five)(i, 5);
		fprintf(out, "%f %f %f %ld %ld %ld\n", t.a, t.b, t.c, f.v[0], f.v[1], f.v[4]);
	}
	int v[] = { 5, -2, 9, 0, 3, 3, -7 };
	F(sort)(v, 7);
	for (int i = 0; i < 7; i++) fprintf(out, "%d ", v[i]);
	int *counter_address = find(translated, "counter");
	fprintf(out, "%d %d %d\n", *counter_address, F(next_counter)(), *counter_address);
}

static void run_stack(int translated, FILE *out)
{
	fprintf(out, "%ld ", F(recursive_array)(3, 40));
	fprintf(out, "%ld %ld ", F(arrays_in_loop)(50), F(aligned_array)(5));
	fprintf(out, "%ld %d ", F(array_of_known_size)(9), F(different_call_sites)());
	for (long k = 0; k < 40; k++) fprintf(out, "%ld ", F(masked_indexes)(k * k, k - 7));
	fprintf(out, "%ld ", F(many_calls)(3000000));
	fprintf(out, "%ld ", F(retry)(5));
	fprintf(out, "%ld\n", F(argument_address)(1, 0, 0, 0, 0, 0, 0, 0, 3, 4));
	int code = setjmp(stopped);
	if (code == 0) {
		fprintf(out, "%ld ", F(stop_if_negative)(3));
		F(stop_if_negative)(-6);
	}
	fprintf(out, "stopped %d\n", code);
}

static void run_variadic(int translated, FILE *out)
{
	char text[200], path[] = "created-XXXXXX";
	int n = F(format)(text, sizeof text, -5, 3.14159, "str", 1L << 40, 2.5f);
	fprintf(out, "%d %s ", n, text);
	n = F(own_variadic)(text, sizeof text);
	fprintf(out, "%d %s ", n, text);
	if (!mkdtemp(path)) fail("mkdtemp", "");
	snprintf(text, sizeof text, "%s/file", path);
	int fd = F(create)(text, O_CREAT | O_WRONLY, 0640);
	struct stat info = { 0 };
	int status = fstat(fd, &info);
	fprintf(out, "%d %o\n", status, info.st_mode & 0777);
	close(fd);
	unlink(text);
	rmdir(path);
	fprintf(out, "%Lf %Lf\n", F(long_double)(1.5L, 0.25), F(call_long_double)(16, 2));
}

static int print_with_list(int translated, char *out, size_t n, const char *f, ...)
{
	va_list args;
	va_start(args, f);
	int r = F(print_list)(out, n, f, args);
	va_end(args);
	return r;
}

static int use_translated;
int native_print_object(char *out, size_t n, void *f, va_list args)
{
	int translated = use_translated;
	return F(print_object_list)(out, n, f, args);
}

/* Format objects are only text here. */
long CFStringGetLength(const void *object) { return strlen(object); }
long CFStringGetMaximumSizeForEncoding(long length, unsigned encoding) { return length; }
_Bool CFStringGetCString(const void *object, char *out, long bytes, unsigned encoding)
{
	return snprintf(out, bytes, "%s", (const char *)object) < bytes;
}
void *CFStringCreateWithCString(void *allocator, const char *text, unsigned encoding) { return strdup(text); }
void *CFAutorelease(void *object) { return object; }

static int print_object_with_list(int translated, char *out, size_t n, void *f, ...)
{
	va_list args;
	va_start(args, f);
	int r = F(print_object_list)(out, n, f, args);
	va_end(args);
	return r;
}

static void run_optional_args(int translated, FILE *out)
{
	char text[200], word[10];
	const char *many = "%d %5.2f %s %*d %c %Lf %ld %x %.*f %p %%m %zu %g %hhd\n";
	int number = 0, n;
	double value = 0;
	F(print_to)(text, sizeof text, many, -1, 2.5, "text", 6, 42, 'c', 1.25L, 1L << 40, 255u, 2, 0.125,
	            (void *)0x10, sizeof text, 1e30, 300);
	fputs(text, out);
	use_translated = translated;
	void *object = "%d %5.2f %s %*d %c %ld %x %.*f %zu %g %i %i\n";
	F(print_object)(text, sizeof text, object, -1, 2.5, "text", 6, 42, 'c', 1L << 40, 255u, 2, 0.125, sizeof text, 1e30, 3, 4);
	fputs(text, out);
	print_object_with_list(translated, text, sizeof text, object, -1, 2.5, "text", 6, 42, 'c', 1L << 40, 255u, 2, 0.125,
	                       sizeof text, 1e30, 3, 4);
	fputs(text, out);
	print_with_list(translated, text, sizeof text, many, -1, 2.5, "text", 6, 42, 'c', 1.25L, 1L << 40,
	                255u, 2, 0.125, (void *)0x10, sizeof text, 1e30, 300);
	fputs(text, out);
	F(print_to)(text, sizeof text, "%3$s %1$*4$d %2$.1f\n", 7, 0.5, "third", 5);
	fputs(text, out);
	n = F(scan)("12 3.5 abc 7", "%d %lf %9s %*d", &number, &value, word);
	fprintf(out, "%d %d %f %s ", n, number, value, word);
	n = F(print_long_double)(text, sizeof text, 1234.5678L);
	fprintf(out, "%d %s %Lf ", n, text, F(scan_long_double)("1.5%Lf2.25"));
	fprintf(out, "%d ", F(count_words)("a", "b", "c", "d", "e", "f", "g", "h", "i", NULL));
	fprintf(out, "%ld\n", F(sum_integers)(7, 1L, -2, 3L, 4, 5L << 33, 6, 7L));
}

static void run_long_double(int translated, FILE *out)
{
	measure_t m = F(scale)((measure_t){ 1.25L, 7 }, 3);
	fprintf(out, "%Lf %d ", m.value, m.unit);
	struct outer o = { 'a', { { 1, 2 }, { 3, 4 } }, { { 5, 6 }, { 7, 8 } }, "text" };
	struct outer r = F(nested_long_double)(o, 9.5L);
	fprintf(out, "%c %s ", r.tag, r.text);
	for (int i = 0; i < 2; i++)
		fprintf(out, "%Lf %d %Lf %Lf ", r.items[i].value, r.items[i].unit, r.grid[i][0], r.grid[i][1]);
	long double _Complex c = F(swap_parts)(__builtin_complex(1.5L, 2.5L));
	fprintf(out, "%Lf %Lf ", __real__ c, __imag__ c);
	fprintf(out, "%Lf\n", F(call_measure)(m));
}

struct thread { int translated; FILE *out; };

static void *run_thread_vars(void *arg)
{
	struct thread *t = arg;
	int translated = t->translated;
	fprintf(t->out, "%ld %ld ", F(count_in_thread)(9), F(count_in_thread)(5));
	fprintf(t->out, "%ld %ld ", F(read_shared)(), shared);
	const char *word = F(next_word)();
	fprintf(t->out, "%s %s\n", word, F(next_word)());
	shared = 40;
	return NULL;
}

static char *run(int translated)
{
	char *text;
	size_t size;
	FILE *out = open_memstream(&text, &size);
	run_pointers(translated, out);
	run_stack(translated, out);
	run_variadic(translated, out);
	run_optional_args(translated, out);
	run_types(translated ? find_translated : find_native, out);
	run_long_double(translated, out);
	struct thread thread = { translated, out };
	run_thread_vars(&thread);
	pthread_t id;
	if (pthread_create(&id, NULL, run_thread_vars, &thread)) fail("pthread_create", "");
	pthread_join(id, NULL);
	fclose(out);
	return text;
}

int main(int argc, char **argv)
{
	if (argc != 3) return 2;
	umask(0);
	image = load_image(argv[1]);
	native = dlopen(argv[2], RTLD_NOW | RTLD_LOCAL);
	if (!native) fail("cannot load", dlerror());
	const char *expected = run(0), *actual = run(1);
	if (!strcmp(expected, actual)) return 0;
	fprintf(stderr, "native:\n%s\ntranslated:\n%s\n", expected, actual);
	return 1;
}
