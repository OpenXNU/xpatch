struct pair { double a, b, c; };
struct pair swap(struct pair p);
int from_macos(int x);
int optional(void) __attribute__((weak_import));

int main(int argc, char **argv) {
	struct pair p = swap((struct pair){ argc, 2, 3 });
#ifdef UNDECLARED
	argc = from_macos(argc);
#endif
	return optional ? optional() : (int)p.a;
}
