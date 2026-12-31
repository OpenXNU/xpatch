/* Runs the same calls in the native and the translated library. Objective-C allows only one class
 * with a name, so each library gets its own process. */
#include "classes.h"
#include "host.m"

int printf(const char *format, ...);
void *dlopen(const char *path, int mode);
void *dlsym(void *library, const char *name);
char *dlerror(void);

void note(long value) { printf(" %ld", value); }
double half(long x) { return x * 0.5; }

int main(int argc, char **argv) {
	void *library = dlopen(argv[1], 2);
	if (!library) {
		printf("%s\n", dlerror());
		return 1;
	}
	const char *names[] = { "shapes", "catches", "blocks", "stubs" };
	for (long x = 0; x < 6; x++) {
		for (int i = 0; i < 4; i++) {
			long (*function)(long) = (long (*)(long))dlsym(library, names[i]);
			printf("%s(%ld):", names[i], x);
			printf(" = %ld\n", function(x));
		}
		long (*hosts)(Host *, long) = (long (*)(Host *, long))dlsym(library, "hosts");
		printf("hosts(%ld):", x);
		printf(" = %ld\n", hosts([Host new], x));
	}
	Class class = (Class)dlsym(library, "OBJC_CLASS_$_Square");
	Square *square = [[class alloc] initWithSide:3];
	struct rect r = [square bounds:(struct rect){ 1, 2, 3, 4 }];
	struct pair p = [square both:(struct pair){ 5, 0.25 }];
	printf("native: %g %g %g %g, %ld %g, %ld, %Lg, %ld\n", r.x, r.y, r.width, r.height, p.a, p.b,
	       [square numbers].v[4], [square exact:7], [square a:1 b:2 c:3 d:4 e:5 f:-6 g:7 h:8.5]);
	return 0;
}
