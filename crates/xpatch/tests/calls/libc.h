#pragma once

/* xpatch knows these functions, so they are not in signatures.h. */
#include <stdarg.h>
#include <stddef.h>

long double modfl(long double x, long double *whole);
long double sqrtl(long double x);
void qsort(void *, size_t, size_t, int (*)(const void *, const void *));
int open(const char *, int, ...);
int snprintf(char *, size_t, const char *, ...);
int sscanf(const char *, const char *, ...);
int vsscanf(const char *, const char *, va_list);
int vsnprintf(char *, size_t, const char *, va_list);
int setjmp(void *);
_Noreturn void longjmp(void *, int);
