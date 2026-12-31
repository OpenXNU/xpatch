#pragma once

/* For variadic functions whose optional arguments are all integers or pointers. */
#define INTEGER_ARGS __attribute__((annotate("xpatch integer args")))

/* For parameters that point to `long double`, or to structs with one. The count is a number or
 * the name of another parameter. */
#define ARRAY(count) __attribute__((annotate("xpatch array " #count)))

/* For constructors and destructors of native C++ classes. On arm64 they return their first
 * argument, on x86_64 they do not. */
#define RETURNS_THIS __attribute__((annotate("xpatch returns this")))

/* For functions that declare an Objective-C method. The first two parameters are the object and
 * the selector. */
#define MESSAGE(selector) __attribute__((annotate("xpatch message " selector)))

/* xpatch compiles a patch once with XPATCH_INFO and reads this array from the object file. */
#ifdef XPATCH_INFO
#define PATCH(library, function, ...) \
	__attribute__((used, section("__DATA,__xpatch"))) \
	static const char xpatch_info[][1024] = { library, function, __VA_ARGS__ }
#else
#define PATCH(library, function, ...) _Static_assert(1, "")
#endif
