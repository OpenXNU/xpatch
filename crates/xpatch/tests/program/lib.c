__attribute__((used, section("__TEXT,__settings"))) static const char settings[] = "read by name";
struct pair { double a, b, c; };
struct pair swap(struct pair p) { return (struct pair){ p.c, p.b, p.a }; }
