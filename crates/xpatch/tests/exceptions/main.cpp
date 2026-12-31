// Compares the order of events in a native and a translated build of the same library.
#include <cstdio>
#include <cstdlib>
#include <dlfcn.h>
#include <exception>
#include <functional>
#include <pthread.h>
#include <stdexcept>
#include <sys/wait.h>
#include <unistd.h>
#include <vector>

using Events = std::vector<long>;

using Function = long (*)(int, long);

enum { INPUTS = 9, TERMINATE_STATUS = 33 };
enum { RUN_FUNCTIONS = 9, RUN_THREAD_LOCAL = 7, RUN_TERMINATES = 9 };
enum { MIXED_FUNCTIONS = 10, MIXED_TERMINATES = 10, MIXED_IN_THREAD = 11 };

static Events events;

extern "C" void note(int code) { events.push_back(code); }

extern "C" void native_throw(int kind)
{
	if (kind == 1) throw 123;
	throw std::runtime_error("native");
}

// Runs the destructors of thread-local variables, like the function in macOS.
extern "C" int __cxa_thread_atexit(void (*)(void *), void *, void *);
extern "C" char __dso_handle;
extern "C" void _tlv_atexit(void (*f)(void *), void *object)
{
	__cxa_thread_atexit(f, object, &__dso_handle);
}

struct NativeGuard {
	~NativeGuard() { note(300); }
};
extern "C" int native_call(int (*f)(int), int x)
{
	NativeGuard g;
	return f(x) + 1;
}

struct Library {
	Function run, mixed;
	int (*callback)(int);
	Events at_load;

	explicit Library(const char *path)
	{
		events.clear();
		void *handle = dlopen(path, RTLD_NOW | RTLD_LOCAL);
		if (!handle) {
			fprintf(stderr, "%s\n", dlerror());
			exit(2);
		}
		at_load = events;
		run = (Function)dlsym(handle, "run");
		mixed = (Function)dlsym(handle, "mixed");
		callback = (int (*)(int))dlsym(handle, "callback");
	}

	template <typename F> static Events record(F f)
	{
		events.clear();
		try {
			events.push_back(f());
		} catch (int i) {
			events.push_back(7000 + i);
		} catch (std::exception &) {
			events.push_back(8000);
		} catch (const char *s) {
			events.push_back(s ? 8500 + s[0] : 8500);
		} catch (...) {
			events.push_back(9000);
		}
		return events;
	}

	static int terminate_status(Function f, int which)
	{
		pid_t child = fork();
		if (child == 0) {
			std::set_terminate([] { _exit(TERMINATE_STATUS); });
			f(which, 0);
			_exit(0);
		}
		int status = 0;
		waitpid(child, &status, 0);
		return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
	}
};

static bool same(const Events &native, const Events &translated, const char *name, int i, long x)
{
	if (native == translated) return true;
	fprintf(stderr, "%s %d %ld\nnative:", name, i, x);
	for (long e : native) fprintf(stderr, " %ld", e);
	fprintf(stderr, "\ntranslated:");
	for (long e : translated) fprintf(stderr, " %ld", e);
	fprintf(stderr, "\n");
	return false;
}

int main(int argc, char **argv)
{
	if (argc != 3) return 2;
	Library translated(argv[1]), native(argv[2]);
	std::set_unexpected([] {
		note(95);
		throw 15;
	});
	bool ok = same(native.at_load, translated.at_load, "load", 0, 0);
	auto compare = [&](Function Library::*f, const char *name, int functions) {
		for (long x = 0; x < INPUTS; x++) {
			for (int i = 0; i < functions; i++)
				ok &= same(Library::record([&] { return (native.*f)(i, x); }),
				           Library::record([&] { return (translated.*f)(i, x); }), name, i, x);
		}
	};
	compare(&Library::run, "run", RUN_FUNCTIONS);
	compare(&Library::mixed, "mixed", MIXED_FUNCTIONS);
	for (int x = 0; x < INPUTS; x++)
		ok &= same(Library::record([&] { return native.callback(x); }),
		           Library::record([&] { return translated.callback(x); }), "callback", 0, x);

	auto in_thread = [&](Function f, int which, long x) {
		return Library::record([&] {
			long result = -1;
			pthread_t thread;
			std::function<void()> body = [&] { result = f(which, x); };
			pthread_create(&thread, nullptr, [](void *body) -> void * {
				(*(std::function<void()> *)body)();
				return nullptr;
			}, &body);
			pthread_join(thread, nullptr);
			return result;
		});
	};
	ok &= same(in_thread(native.run, RUN_THREAD_LOCAL, 0),
	           in_thread(translated.run, RUN_THREAD_LOCAL, 0), "thread", 0, 0);
	for (long depth = 0; depth < 4; depth++)
		ok &= same(in_thread(native.mixed, MIXED_IN_THREAD, depth),
		           in_thread(translated.mixed, MIXED_IN_THREAD, depth), "end thread", 0, depth);
	for (const Library *library : { &native, &translated }) {
		ok &= Library::terminate_status(library->run, RUN_TERMINATES) == TERMINATE_STATUS;
		ok &= Library::terminate_status(library->mixed, MIXED_TERMINATES) == TERMINATE_STATUS;
	}
	return ok ? 0 : 1;
}
