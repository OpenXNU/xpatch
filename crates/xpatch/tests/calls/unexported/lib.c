#include "types.h"

static vector add(vector a, vector b)
{
	return (vector){ a.x + b.x, a.y + b.y, a.z + b.z };
}

static double twice(double x) { return x * 2; }
static void *const functions[] = { add, twice };

void *get_function(unsigned i) { return functions[i % 2]; }
