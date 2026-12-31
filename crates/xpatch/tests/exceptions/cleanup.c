/* C code has its own personality function for the cleanup attribute. */
#include "signatures.h"

static void leave(int *n) { note(-*n); }

long call_with_cleanup(int x)
{
	__attribute__((cleanup(leave))) int n = 600 + x;
	note(n);
	return native_call(callback, x) + 1;
}

long c_layer(int depth, int x)
{
	__attribute__((cleanup(leave))) int n = 610 + depth;
	note(n);
	if (depth == 0 && x == 100) end_thread();
	return layer(depth, x) + 1;
}
