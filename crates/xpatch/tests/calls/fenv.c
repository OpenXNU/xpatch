#include "signatures.h"

#pragma STDC FENV_ACCESS ON

#ifdef __aarch64__
enum { UP = 0x400000, DOWN = 0x800000, OVERFLOW = 4, INEXACT = 16 };
typedef struct { unsigned long flags, control; } environment;
#else
enum { UP = 0x800, DOWN = 0x400, OVERFLOW = 8, INEXACT = 32 };
typedef struct { int words[8]; } environment;
#endif
int fesetround(int mode);
int fegetround(void);
int feclearexcept(int flags);
int fetestexcept(int flags);
int fegetenv(environment *env);
int fesetenv(const environment *env);

static double divide(double a, double b, int mode)
{
	int old = fegetround();
	if (fesetround(mode)) return -1;
	double r = a / b;
	fesetround(old);
	return r;
}
double rounding_width(double a, double b) { return divide(a, b, UP) - divide(a, b, DOWN); }

int raised_flags(double a, double b)
{
	feclearexcept(OVERFLOW | INEXACT);
	volatile double r = a * b;
	(void)r;
	int flags = fetestexcept(OVERFLOW | INEXACT);
	return !!(flags & OVERFLOW) * 2 + !!(flags & INEXACT);
}

double restored_environment(double a, double b)
{
	environment env;
	fegetenv(&env);
	fesetround(UP);
	double up = a / b;
	fesetenv(&env);
	return (up - a / b) + (fegetround() == 0);
}
