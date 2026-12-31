#include <stdarg.h>

struct pair {
	long a;
	double b;
};

int callback(int x);
long run(int which, long x);
long mixed(int which, long x);
long layer(int depth, int x);
long call_with_cleanup(int x);
long c_layer(int depth, int x);
long objects(int x);

void note(int code);
void native_throw(int kind);
int native_call(int (*f)(int), int x);
void save_exception(void);
void throw_saved(void);
void throw_foreign(int id);
void end_thread(void);
double half(int x);
struct pair native_convert(struct pair (*f)(double, struct pair), double scale, struct pair p);
int native_format(const char *format, ...);
int vnative_format(const char *format, va_list args);

#ifndef __OBJC__
typedef void *id;
#endif
void *native_object(int x);
int objc_sync_enter(id object);
int objc_sync_exit(id object);
_Noreturn void objc_terminate(void);
