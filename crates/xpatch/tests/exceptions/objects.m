#include "signatures.h"

__attribute__((objc_root_class, objc_exception)) @interface Problem
@end

static long handle(int x)
{
	id object = (__bridge id)native_object(x);
	@try {
		@synchronized(object) {
			if (x < 3) @throw object;
			if (x < 5) return layer(1, x);
			if (x < 7) return native_call(callback, x - 4);
			note(620);
		}
	} @catch (Problem *problem) {
		note(621);
		if (x == 2) @throw;
		return 622;
	} @finally {
		note(623);
	}
	return 624;
}

long objects(int x)
{
	@try {
		return handle(x);
	} @catch (id object) {
		return object == (__bridge id)native_object(x) ? 625 : 626;
	} @catch (...) {
		note(627);
		if (x == 3) @throw;
		return 628;
	}
}
