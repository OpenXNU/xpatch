struct pair { double a, b, c; };
struct pair swap(struct pair p) { return (struct pair){ p.c, p.b, p.a }; }
