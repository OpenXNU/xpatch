#include "classes.h"
#include <stdarg.h>

static long live;

@implementation Shape
+ (void)load { note(700); }
+ (void)initialize { note(701); }
+ (long)count { return live; }
- (id)initWithTag:(long)tag {
	self = [super init];
	if (self) {
		_tag = tag;
		_scale = 1;
		number = ++live;
	}
	return self;
}
- (void)dealloc {
	note(710 + _tag);
	live--;
	self.owner = nil;
	[super dealloc];
}
- (double)area { return 0; }
- (long)sum:(long)a with:(int)b and:(double)c { return a + b + (long)c + number; }
- (struct rect)bounds:(struct rect)r {
	return (struct rect){ r.y, r.x, r.height * self.scale, r.width };
}
- (long double)exact:(long double)x { return x / 2; }
- (long)a:(long)a b:(long)b c:(long)c d:(long)d e:(long)e f:(int)f g:(short)g h:(double)h {
	return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + (long)(9 * h);
}
- (long)add:(int)count, ... {
	va_list args;
	va_start(args, count);
	long sum = number;
	for (int i = 0; i < count; i++) sum = sum * 2 + va_arg(args, long);
	va_end(args);
	return sum;
}
- (long)arrayWithObjects:(id)first, ... {
	va_list args;
	va_start(args, first);
	long count = number;
	for (id next = first; next; next = va_arg(args, id)) count++;
	va_end(args);
	return count;
}
- (struct exact)twice:(struct exact)e { return (struct exact){ { e.first.value * 2 }, e.second + number }; }
- (long)ignore:(struct nothing)n { return number; }
- (void)fail { @throw self; }
@end

@implementation Square
- (id)initWithSide:(double)length {
	self = [super initWithTag:4];
	if (self) side = length;
	return self;
}
- (double)area { return side * side * self.scale; }
- (long)corners { return 4; }
- (struct rect)bounds:(struct rect)r {
	struct rect of_super = [super bounds:r];
	of_super.width += side;
	return of_super;
}
- (long double)exact:(long double)x { return [super exact:x] + 1; }
- (struct exact)twice:(struct exact)e { return [super twice:[super twice:e]]; }
@end

@implementation Shape (More)
- (struct pair)both:(struct pair)p { return (struct pair){ p.a + self.tag, p.b + [self area] }; }
- (struct big)numbers { return (struct big){ { number, 2, 3, 4, self.tag } }; }
@end

static long total(struct rect r) { return (long)(r.x + 10 * r.y + 100 * r.width + 1000 * r.height); }

long shapes(long x) {
	Square *square = [[Square alloc] initWithSide:half(x)];
	Shape *shape = [[Shape alloc] initWithTag:x];
	square.scale = 2;
	id<Area> all[2] = { square, shape };
	long result = 0;
	for (int i = 0; i < 2; i++) {
		result += (long)[all[i] area];
		if ([(id)all[i] respondsToSelector:@selector(corners)]) result += [all[i] corners] * 1000;
		if ([(id)all[i] conformsToProtocol:@protocol(Area)]) result += 5;
	}
	note(result);
	note([shape sum:x with:2 and:3.5] + [Shape count] * 100);
	struct pair p = [square both:(struct pair){ x, 0.5 }];
	note(p.a * 7 + (long)p.b);
	note(total([square bounds:(struct rect){ 1, 2, 3, half(x) }]));
	note((long)(9 * [square exact:half(x)]));
	struct exact e = [square twice:(struct exact){ { half(x) }, x }];
	note((long)(4 * e.first.value) + e.second);
	note([shape ignore:(struct nothing){}]);
	note([square numbers].v[4] + [shape numbers].v[0]);
	note([shape a:1 b:2 c:3 d:4 e:x f:-6 g:7 h:0.5]);
	note([square isKindOfClass:[Shape class]] * 2 + [shape isKindOfClass:[Square class]]);
	shape.owner = square;
	[square release];
	note([shape add:3, x, 5L, 7L]);
	note([Shape count]);
	[shape dealloc];
	return result;
}

long catches(long x) {
	Shape *shape = x % 2 ? [[Square alloc] initWithSide:half(x)] : [[Shape alloc] initWithTag:x];
	long result = 0;
	@try {
		[shape fail];
	} @catch (Square *square) {
		result = 1000 + (long)[square area];
	} @catch (Shape *other) {
		result = 2000 + other.tag;
	} @finally {
		note(720);
	}
	[shape dealloc];
	return result;
}

long hosts(Host *host, long x) {
	struct big numbers = [host numbersFrom:x];
	note(numbers.v[0] + 10 * numbers.v[4]);
	note([host sum:3, 1L, 20L, x]);
	note(total([host area:(struct rect){ x, 2, 3, 4 } scale:0.5]));
	note((long)([host tag] * 2) + [[[Shape alloc] initWithTag:x] tag]);
	note(total([host numbers]));
	note([host bounds:(struct pair){ x, 2.5 }]);
	struct pair p = [host both:(struct rect){ x, 2, 3, 4 }];
	note(p.a * 10 + (long)p.b);
	Host *none = nil;
	note(total([none numbers]) + [none bounds:p]);
	note(total([none frameWithScale:2]));
	return total([host frameWithScale:half(x)]);
}

long blocks(long x) {
	__block long sum = 0;
	long (^add)(long, double) = ^(long a, double b) {
		sum += a + (long)b;
		return sum + x;
	};
	add(3, 4.5);
	return add(x, 2.0) + sum;
}
#ifdef __aarch64__
/* The linker makes a function for this name, which loads the selector. */
long count_stub(Class class) __asm__("_objc_msgSend$count");
#endif

long stubs(long x) {
	Shape *shape = [[Shape alloc] initWithTag:x];
#ifdef __aarch64__
	long result = count_stub([Shape class]);
#else
	long result = [Shape count];
#endif
	[shape dealloc];
	return result;
}
