/* A class of another library, which is not translated. */
#include "classes.h"
#include <stdarg.h>

@implementation Host
- (struct rect)frameWithScale:(double)scale { return (struct rect){ scale, 2, 3 * scale, 4 }; }
- (struct big)numbersFrom:(long)first {
	return (struct big){ { first, first + 1, first + 2, first + 3, first + 4 } };
}
- (long)sum:(int)count, ... {
	va_list args;
	va_start(args, count);
	long sum = 0;
	for (int i = 0; i < count; i++) sum = sum * 3 + va_arg(args, long);
	va_end(args);
	return sum;
}
- (struct rect)area:(struct rect)r scale:(double)scale {
	return (struct rect){ r.x * scale, r.y, r.width, r.height * scale };
}
- (double)tag { return 6.5; }
- (struct rect)numbers { return (struct rect){ 5, 6, 7, 8 }; }
- (long)bounds:(struct pair)p { return p.a * 3 + (long)(p.b * 2); }
- (struct pair)both:(struct rect)r { return (struct pair){ (long)(r.x + r.height), r.y * r.width }; }
@end
