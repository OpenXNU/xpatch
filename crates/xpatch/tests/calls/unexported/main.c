#include "macho_loader.h"
#include "types.h"

int main(int argc, char **argv)
{
	if (argc != 2) return 2;
	struct image image = load_image(argv[1]);
	__typeof__(get_function) *get = find_symbol(image, "get_function");
	vector (*add)(vector, vector) = get(0);
	double (*twice)(double) = get(1);
	vector v = add((vector){ 1, 2, 3 }, (vector){ 10, 20, 30 });
	return v.x != 11 || v.y != 22 || v.z != 33 || twice(4) != 8;
}
