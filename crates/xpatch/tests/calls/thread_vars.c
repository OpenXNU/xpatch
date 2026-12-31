#include "signatures.h"

_Thread_local int thread_counter = 5;
static _Thread_local long history[4];
static _Thread_local _Alignas(32) long aligned = 9;
static _Thread_local const char *word = "abcdef";

long count_in_thread(long n)
{
	long r = 0;
	for (long i = 0; i < n; i++) {
		thread_counter += (int)triple(i);
		history[i & 3] += thread_counter;
		aligned++;
		r += history[(i + 1) & 3];
	}
	return r + aligned + ((unsigned long)&aligned & 31);
}

long read_shared(void) { return ++shared; }

const char *next_word(void) { return word++; }
