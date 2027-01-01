/* clang supports the calling convention of Swift in C, so the test does not need swiftc. */
#ifdef __APPLE__
#define SYMBOL(name) __asm__("_$s7Library" name)
#else
#define SYMBOL(name) __asm__("$s7Library" name)
#endif
#define SWIFT __attribute__((swiftcall))
#define SELF __attribute__((swift_context))
#define ERROR __attribute__((swift_error_result))

#define ASYNC __attribute__((swiftasynccall))
#define CONTEXT __attribute__((swift_async_context))

struct counter { long value; };
struct integers { long a, b, c, d; };
struct numbers { double a, b, c, d; };
struct large { long values[6]; };

SWIFT long add(long amount, SELF struct counter *self, ERROR void **error) SYMBOL("3add");
SWIFT struct integers integers(long first) SYMBOL("8integers");
SWIFT struct numbers numbers(double first) SYMBOL("7numbers");
SWIFT struct large large(long first) SYMBOL("5large");
SWIFT long ten(long a, long b, long c, long d, long e, long f, long g, long h, long i, long j)
	SYMBOL("3ten");
SWIFT long call_native(long x, SELF struct counter *self, ERROR void **error) SYMBOL("4call");

SWIFT long small(long a, long b, long c, long d, long e, long f, long g, long h, char i, int j,
		 short k, char l, long m, char n) SYMBOL("5small");
SWIFT long call_pair(int x) SYMBOL("8callpair");
SWIFT long call_small(__typeof__(small) *function) SYMBOL("9callsmall");
long keep(struct counter *object) SYMBOL("4keep");
long keep_objc(struct counter *object) SYMBOL("9keep_objc");

void drop(struct counter **object) SYMBOL("4drop");

struct context {
	ASYNC void (*resume)(long result, CONTEXT struct context *context);
	long left, sum;
};
#define NINE long a, long b, long c, long d, long e, long f, long g, long h, char i
ASYNC void add_all(long left, CONTEXT struct context *context) SYMBOL("6addallyySiYaF");
ASYNC void nine(NINE, CONTEXT struct context *context) SYMBOL("4nineyySi_S7is4Int8VtYaF");
/* These do not use their last arguments, only the names tell how many there are. */
#define SEVEN long a, long b, long c, long d, long e, long f, long g
ASYNC void seven(SEVEN, CONTEXT struct context *context) SYMBOL("5sevenyySi_S6itYaF");
ASYNC void eight(SEVEN, long h, CONTEXT struct context *context) SYMBOL("5eightyySi_S7itYaF");
ASYNC void eleven(SEVEN, long h, int i, int j, long k, CONTEXT struct context *context)
	SYMBOL("6elevenyySi_S7is5Int32VACSitYaF");
ASYNC void pass_nine(__typeof__(nine) *function, CONTEXT struct context *context)
	SYMBOL("8passnineyyyySi_S7is4Int8VtYaXEYaF");

/* These are in the main program. Swift does not extend small arguments, but C functions for x86_64
 * rely on that, so this one takes larger ones there. */
#ifdef __APPLE__
SWIFT long native_small(long a, long b, long c, long d, long e, long f, long g, long h, char i,
			int j, short k, char l, long m, char n) SYMBOL("11nativesmall");
SWIFT long native_pair(long a, long b, long c, long d, long e, long f, long g, long h, int i,
		       int j, long k) SYMBOL("10nativepair");
#else
SWIFT long native_small(long a, long b, long c, long d, long e, long f, long g, long h, long i,
			long j, long k, long l, long m, long n) SYMBOL("11nativesmall");
SWIFT long native_pair(long a, long b, long c, long d, long e, long f, long g, long h, long i,
		       long j, long k) SYMBOL("10nativepair");
#endif
ASYNC void native_step(long left, long sum, __typeof__(add_all) *next,
		       CONTEXT struct context *context) SYMBOL("10nativestepyyYaF");
SWIFT struct integers native(long x, SELF struct counter *self, ERROR void **error)
	SYMBOL("6native");
