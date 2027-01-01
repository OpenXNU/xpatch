#pragma once

#include "xpatch.h"

struct pair { long a; double b; };
struct rect { double x, y, width, height; };
struct big { long v[5]; };
struct exact { struct { long double value; } first; long second; };
struct nothing {};

void note(long value);
double half(long x);

#ifndef __OBJC__
long host_sum(void *self, void *selector, int count, ...) MESSAGE("sum:") INTEGER_ARGS;
long shape_add(void *self, void *selector, int count, ...) MESSAGE("add:") INTEGER_ARGS;

long shapes(long x);
long catches(long x);
long blocks(long x);
long stubs(long x);
long hosts(void *host, long x);
#endif
