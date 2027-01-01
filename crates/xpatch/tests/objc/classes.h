#pragma once

#include "signatures.h"

typedef signed char BOOL;
#define nil ((id)0)

__attribute__((objc_root_class))
@interface NSObject {
	Class isa;
}
+ (id)new;
+ (id)alloc;
+ (Class)class;
- (id)init;
- (Class)class;
- (void)dealloc;
- (void)release;
- (BOOL)isKindOfClass:(Class)class;
- (BOOL)respondsToSelector:(SEL)selector;
- (BOOL)conformsToProtocol:(Protocol *)protocol;
@end

@interface Host : NSObject
- (struct rect)frameWithScale:(double)scale;
- (struct big)numbersFrom:(long)first;
- (long)sum:(int)count, ...;
- (struct rect)area:(struct rect)r scale:(double)scale;
/* Shape has methods with these names and other types. */
- (double)tag;
- (struct rect)numbers;
- (long)bounds:(struct pair)p;
- (struct pair)both:(struct rect)r;
@end

@protocol Area
- (double)area;
@optional
- (long)corners;
@end

@interface Shape : NSObject <Area> {
	long number;
}
@property(nonatomic) double scale;
@property(nonatomic) long tag;
@property(nonatomic, retain) id owner;
+ (long)count;
- (id)initWithTag:(long)tag;
- (long)sum:(long)a with:(int)b and:(double)c;
- (struct rect)bounds:(struct rect)r;
- (long double)exact:(long double)x;
- (long)a:(long)a b:(long)b c:(long)c d:(long)d e:(long)e f:(int)f g:(short)g h:(double)h;
- (struct exact)twice:(struct exact)e;
- (long)ignore:(struct nothing)n;
- (void)fail;
- (long)add:(int)count, ...;
@end

@interface Square : Shape {
	double side;
}
- (id)initWithSide:(double)side;
@end

@interface Shape (More)
- (struct pair)both:(struct pair)p;
- (struct big)numbers;
@end
