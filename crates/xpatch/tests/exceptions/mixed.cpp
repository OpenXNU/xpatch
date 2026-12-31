#pragma clang diagnostic ignored "-Wdynamic-exception-spec"
#pragma clang diagnostic ignored "-Wexceptions"
extern "C" {
#include "signatures.h"
}

#define NOINLINE __attribute__((noinline))

namespace {

struct Guard {
	int n;
	Guard(int n) : n(n) { note(n); }
	~Guard() { note(-n); }
};

struct Root { int root; Root(int r) : root(r) {} virtual ~Root() { note(1300 + root); } };
struct Left : virtual Root { int left = 2; Left(int r) : Root(r) {} };
struct Right : virtual Root { int right = 3; Right(int r) : Root(r) {} };
struct Diamond : Left, Right {
	int own;
	Diamond(int own) : Root(own), Left(own), Right(own), own(own) {}
};
struct Hidden : private Root { Hidden() : Root(8) {} };

NOINLINE void throw_object(int x)
{
	static Diamond shared(6);
	switch (x) {
	case 0: throw Diamond(1);
	case 1: throw Right(2);
	case 2: throw &shared;
	case 3: throw (Left *)&shared;
	case 4: throw Hidden();
	case 5: throw nullptr;
	case 6: throw 1ull;
	default: note(98);
	}
}

NOINLINE long inheritance(int x)
{
	try {
		try {
			throw_object(x);
			return 0;
		} catch (Right &r) {
			return r.right * 100 + r.root;
		} catch (Right *r) {
			return r ? r->right * 1000 + r->root : 999;
		}
	} catch (const Root *r) {
		return 5000 + r->root;
	} catch (Root &r) {
		return 6000 + r.root;
	} catch (unsigned long long v) {
		return 7000 + (long)v;
	} catch (...) {
		return 8000;
	}
}

struct ThrowsInside {
	int x;
	~ThrowsInside()
	{
		try {
			Guard g(210);
			throw x;
		} catch (int v) {
			note(2000 + v);
		}
	}
};

NOINLINE long nested(int x)
{
	try {
		ThrowsInside t{ x };
		try {
			throw_object(x);
		} catch (Root &r) {
			ThrowsInside u{ x + 10 };
			throw half(r.root);
		} catch (...) {
			Guard g(211);
			try {
				throw;
			} catch (unsigned long long v) {
				note((int)v);
			}
			throw;
		}
	} catch (double d) {
		return (long)(d * 10);
	} catch (...) {
		return -7;
	}
	return 1;
}

NOINLINE long saved(int x)
{
	try {
		throw_object(x);
	} catch (...) {
		save_exception();
	}
	Guard g(220);
	try {
		throw_saved();
	} catch (Right &r) {
		return r.root;
	}
	return 2;
}

NOINLINE long foreign(int x)
{
	Guard g(230);
	try {
		Guard h(231);
		try {
			throw_foreign(x);
		} catch (int) {
			note(97);
		} catch (...) {
			note(232);
			if (x & 1) throw;
			if (x & 2) throw 12;
		}
	} catch (int i) {
		return i;
	} catch (...) {
		return 233;
	}
	return 234;
}

NOINLINE void only_some(int x) throw(int, Root, const char *)
{
	Guard g(240);
	if (x == 7) throw 13;
	if (x == 8) throw "text";
	throw_object(x);
}

NOINLINE long specified(int x)
{
	try {
		only_some(x);
	} catch (int i) {
		return i;
	} catch (Root &r) {
		return r.root;
	} catch (const char *s) {
		return s ? s[1] : 998;
	}
	return 3;
}

NOINLINE void nothing() throw() { throw_object(0); }

struct Member {
	int n;
	Member(int n, int bad) : n(n)
	{
		if (n == bad) throw n;
		note(250 + n);
	}
	~Member() { note(-250 - n); }
};
struct Whole : Member {
	Member a, b;
	Member rest[2];
	Whole(int bad) try
		: Member(0, bad), a(1, bad), b(2, bad), rest{ { 3, bad }, { 4, bad } }
	{
		if (bad == 5) throw 5;
	} catch (int &i) {
		i += 100;
	}
};

NOINLINE long constructors(int x)
{
	try {
		Whole *w = new Whole(x);
		delete w;
	} catch (int i) {
		return i;
	}
	return 4;
}

struct pair convert(double scale, struct pair p)
{
	Guard g(260);
	if (scale > 1.5) throw_object((int)p.a);
	return { (long)p.b, p.b * scale };
}

NOINLINE long through_types(int x)
{
	try {
		struct pair p = native_convert(convert, half(x), { x - 1, 1.5 });
		return p.a * 10 + (long)p.b;
	} catch (Root &r) {
		return 300 + r.root;
	}
}

NOINLINE long through_variadic(int x)
{
	Guard g(270);
	try {
		return native_format("%d %.1f %s", x, half(x), x > 4 ? "bad" : "good");
	} catch (const char *s) {
		return s[0];
	}
}

} // namespace

long layer(int depth, int x)
{
	Guard g(280 + depth);
	try {
		if (depth == 0) {
			throw_object(x);
			return 281;
		}
		return c_layer(depth - 1, x) + 1;
	} catch (Root &r) {
		if (depth != 2) throw;
		return r.root;
	} catch (unsigned long long) {
		if (depth == 1) throw 14;
		throw;
	}
}

long mixed(int which, long value)
{
	int x = (int)value;
	switch (which) {
	case 0: return inheritance(x);
	case 1: return nested(x);
	case 2: return saved(x);
	case 3: return foreign(x);
	case 4: return specified(x);
	case 5: return constructors(x);
	case 6: return through_types(x);
	case 7: return through_variadic(x);
	case 8: return layer(3, x);
	case 9: return objects(x);
	case 10: nothing(); return 0;
	default: {
		Guard g(290);
		try {
			return c_layer(x, 100);
		} catch (int i) {
			return i;
		}
	}
	}
}
