// Native functions that throw, and the part of the Objective-C runtime that handles exceptions.
// Like the one of macOS, it throws objects as C++ exceptions.
#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <cxxabi.h>
#include <exception>
#include <pthread.h>
#include <unwind.h>
#include <utility>

struct pair { long a; double b; };

extern "C" {

void note(int code);

static const _Unwind_Exception_Class FOREIGN_CLASS = 0x5445535400000000;

static std::exception_ptr last;
void save_exception() { last = std::current_exception(); }
void throw_saved()
{
	if (last) std::rethrow_exception(std::exchange(last, nullptr));
}

struct Foreign {
	_Unwind_Exception header;
	int id;
};

void throw_foreign(int id)
{
	auto *e = new Foreign();
	e->header.exception_class = FOREIGN_CLASS;
	e->header.exception_cleanup = [](_Unwind_Reason_Code, _Unwind_Exception *header) {
		auto *e = (Foreign *)header;
		note(400 + e->id);
		delete e;
	};
	e->id = id;
	_Unwind_RaiseException(&e->header);
	note(96);
}

void end_thread() { pthread_exit(nullptr); }

double half(int x) { return x * 0.5; }

struct pair native_convert(struct pair (*f)(double, struct pair), double scale, struct pair p)
{
	struct pair out = f(scale, p);
	out.a += 1;
	return out;
}

int vnative_format(const char *format, va_list args)
{
	char text[64];
	int n = vsnprintf(text, sizeof(text), format, args);
	for (int i = 0; i < n; i++) note(text[i]);
	if (strstr(text, "bad")) throw (const char *)"bad";
	return n;
}

struct EndArgs {
	va_list &args;
	~EndArgs() { va_end(args); }
};

int native_format(const char *format, ...)
{
	va_list args;
	va_start(args, format);
	EndArgs end{ args };
	return vnative_format(format, args);
}

struct objc_object { int x; };
struct Problem : objc_object {};
static objc_object plain;
static Problem problem;

void *native_object(int x) { return x == 0 ? &plain : &problem; }
void objc_exception_throw(void *object)
{
	if (object == &problem) throw &problem;
	throw &plain;
}
void objc_exception_rethrow() { throw; }
void *objc_begin_catch(void *exception) { return abi::__cxa_begin_catch(exception); }
void objc_end_catch() { abi::__cxa_end_catch(); }
int objc_sync_enter(void *) { note(630); return 0; }
int objc_sync_exit(void *) { note(-630); return 0; }
void *objc_retain(void *object) { return object; }
void objc_release(void *) {}

_Unwind_Reason_Code __gxx_personality_v0(
	int, _Unwind_Action, _Unwind_Exception_Class, _Unwind_Exception *, _Unwind_Context *);
_Unwind_Reason_Code __objc_personality_v0(
	int version, _Unwind_Action actions, _Unwind_Exception_Class kind,
	_Unwind_Exception *exception, _Unwind_Context *context)
{
	return __gxx_personality_v0(version, actions, kind, exception, context);
}
void objc_terminate() { std::terminate(); }
asm(".globl OBJC_EHTYPE_id, \"OBJC_EHTYPE_$_Problem\"\n"
    ".set OBJC_EHTYPE_id, _ZTIP11objc_object\n"
    ".set \"OBJC_EHTYPE_$_Problem\", _ZTIP7Problem\n");

} // extern "C"
