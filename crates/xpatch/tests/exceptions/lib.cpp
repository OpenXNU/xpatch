// Every constructor, destructor and handler calls note(), so the order can be compared.
extern "C" {
void note(int code);
void native_throw(int kind);
int native_call(int (*f)(int), int x);
int callback(int x);
long run(int which, long x);
long call_with_cleanup(int x);
}

#define NOINLINE __attribute__((noinline))

namespace {

struct Base {
	int v;
	Base(int v) : v(v) { note(1000 + v); }
	Base(const Base &o) : v(o.v) { note(1100 + v); }
	virtual ~Base() { note(1200 + v); }
	virtual int id() { return v; }
};
struct Derived : Base {
	int w;
	Derived(int v, int w) : Base(v), w(w) {}
	int id() override { return v * 100 + w; }
};
struct Other { long a[4]; };
struct Guard {
	int n;
	Guard(int n) : n(n) { note(n); }
	~Guard() { note(-n); }
};
struct Global { int x; Global() : x(5) { note(500); } } global;

struct Shape {
	virtual long area(long x) = 0;
	virtual ~Shape() {}
};
struct Square : Shape {
	long area(long x) override { return x * x; }
};
struct Triangle : Shape {
	long k;
	Triangle(long k) : k(k) {}
	long area(long x) override
	{
		if (x < 0) throw Derived(3, 4);
		return x * k / 2;
	}
};

NOINLINE void throw_kind(int k)
{
	Guard g(10 + k);
	switch (k) {
	case 0: throw 42;
	case 1: throw Derived(5, 6);
	case 2: throw Base(7);
	case 3: throw Other{ { 1, 2, 3, 4 } };
	case 4: throw "text";
	case 5: native_throw(1); break;
	case 6: native_throw(2); break;
	case 7: throw 2.5;
	default: note(99);
	}
}

NOINLINE int catch_some(int k)
{
	Guard g(50);
	try {
		Guard h(51);
		throw_kind(k);
		return 0;
	} catch (int i) {
		note(i);
		return i;
	} catch (Derived &d) {
		return d.id();
	} catch (Base &b) {
		return b.id() + 1;
	} catch (const char *s) {
		return s[0];
	}
}

NOINLINE int catch_all(int k)
{
	try {
		return catch_some(k);
	} catch (Other &o) {
		return (int)o.a[3];
	} catch (...) {
		note(77);
		return -1;
	}
}

NOINLINE int rethrow(int k)
{
	try {
		try {
			throw_kind(k);
		} catch (Base &b) {
			b.v += 1;
			throw;
		}
	} catch (Base &b) {
		return b.id();
	} catch (...) {
		return -2;
	}
	return 3;
}

NOINLINE long with_variable_stack(long n, int k)
{
	long r = 0;
	for (long i = 1; i < n; i++) {
		long a[i];
		for (long j = 0; j < i; j++) a[j] = j + i;
		try {
			throw_kind(k);
			r += a[i - 1];
		} catch (int v) {
			r += a[i - 1] + v;
		} catch (Base &b) {
			r += b.id() - a[0];
		}
	}
	return r;
}

NOINLINE long virtual_calls(long x)
{
	Square s;
	Triangle t(6);
	Shape *volatile shapes[] = { &s, &t };
	long r = 0;
	for (int i = 0; i < 2; i++) {
		try {
			r += shapes[i]->area(x);
		} catch (Base &b) {
			r += b.id();
		}
	}
	return r;
}

NOINLINE long new_and_delete(long x)
{
	Shape *p = x ? (Shape *)new Square : (Shape *)new Triangle(4);
	long r = p->area(6) + (dynamic_cast<Square *>(p) ? 1000 : 0);
	delete p;
	return r;
}

NOINLINE int through_c(int x)
{
	try {
		return (int)call_with_cleanup(x);
	} catch (int i) {
		return i + 3000;
	}
}

thread_local Guard per_thread(700);

NOINLINE int through_native(int x)
{
	try {
		return native_call(callback, x);
	} catch (int i) {
		return i + 1000;
	} catch (Base &b) {
		return b.id() + 2000;
	}
}

NOINLINE void not_allowed_to_throw(int k) noexcept { throw_kind(k); }

} // namespace

int callback(int x)
{
	Guard g(200);
	if (x == 1) throw 9;
	if (x == 2) throw Derived(8, 1);
	if (x == 3) native_throw(1);
	return x * 2;
}

long run(int which, long x)
{
	switch (which) {
	case 0: return catch_all((int)x);
	case 1: return rethrow((int)x);
	case 2: return with_variable_stack(9, (int)x);
	case 3: return virtual_calls(x - 2);
	case 4: return through_native((int)x);
	case 5: return new_and_delete(x);
	case 6: return through_c((int)x);
	case 7: return ++per_thread.n;
	case 8: throw_kind((int)x); return global.x;
	default: not_allowed_to_throw((int)x); return 0;
	}
}
