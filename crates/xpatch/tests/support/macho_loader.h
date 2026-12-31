/* Loads an x86_64 dylib on Linux. Imports are looked up in the test program. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

enum {
	LC_SEGMENT_64 = 0x19,
	LC_SYMTAB = 0x2,
	LC_DYLD_CHAINED_FIXUPS = 0x80000034u,
	MACH_HEADER_BYTES = 32,
	SEGMENT_COMMAND_BYTES = 72,
	SECTION_BYTES = 80,
	NLIST_BYTES = 16,
	MOD_INIT_FUNC_POINTERS = 0x9,
	THREAD_LOCAL_REGULAR = 0x11,
	THREAD_LOCAL_ZEROFILL = 0x12,
	THREAD_LOCAL_VARIABLES = 0x13,
	THREAD_LOCAL_VARIABLE_POINTERS = 0x14,
	INIT_FUNC_OFFSETS = 0x16,
	CHAIN_END = 0xffff,
	IMAGE_BYTES = 16 << 20,
};

struct image { unsigned char *file, *base; };

static uint16_t u16(const void *p) { uint16_t v; memcpy(&v, p, 2); return v; }
static uint32_t u32(const void *p) { uint32_t v; memcpy(&v, p, 4); return v; }
static uint64_t u64(const void *p) { uint64_t v; memcpy(&v, p, 8); return v; }

static void fail(const char *what, const char *name) {
	fprintf(stderr, "loader: %s %s\n", what, name);
	exit(100);
}

#define FOR_EACH_COMMAND(image, c) \
	for (unsigned char *c = image.file + MACH_HEADER_BYTES, \
	     *end = c + u32(image.file + 20); c < end; c += u32(c + 4))

static void *lookup(const char *name) {
	void *found = dlsym(RTLD_DEFAULT, name + 1);
	if (!found) fail("missing symbol", name);
	return found;
}

struct thread_descriptor { void *getter; const char *name; uint64_t offset; };

static struct { const unsigned char *start, *end; } thread_values;

/* Imported variables have a name. The others are at an offset in a copy of their values. */
__attribute__((used)) static void *thread_var_address(struct thread_descriptor *d) {
	static __thread char *values;
	if (d->name) return lookup(d->name);
	if (!values) {
		size_t size = thread_values.end - thread_values.start;
		values = aligned_alloc(64, (size + 63) & ~63);
		memcpy(values, thread_values.start, size);
	}
	return values + d->offset;
}

/* Callers expect that this only changes rax and rdi. */
void thread_var_getter(void);
__asm__(".text\nthread_var_getter:\n"
        "pushq %rbp\nmovq %rsp, %rbp\npushq %rcx\npushq %rdx\npushq %rsi\npushq %r8\npushq %r9\n"
        "pushq %r10\npushq %r11\nandq $-64, %rsp\nsubq $576, %rsp\nfxsave64 (%rsp)\n"
        "callq thread_var_address\nfxrstor64 (%rsp)\nleaq -56(%rbp), %rsp\n"
        "popq %r11\npopq %r10\npopq %r9\npopq %r8\npopq %rsi\npopq %rdx\npopq %rcx\npopq %rbp\nretq\n");

static void prepare_thread_vars(struct image image) {
	FOR_EACH_COMMAND(image, c) {
		if (u32(c) != LC_SEGMENT_64) continue;
		for (uint32_t i = 0; i < u32(c + 64); i++) {
			const unsigned char *section = c + SEGMENT_COMMAND_BYTES + SECTION_BYTES * i;
			unsigned char *data = image.base + u64(section + 32), *end = data + u64(section + 40);
			uint32_t type = u32(section + 64) & 0xff;
			if (type == THREAD_LOCAL_VARIABLES)
				for (; data < end; data += sizeof(struct thread_descriptor))
					((struct thread_descriptor *)data)->getter = thread_var_getter;
			if (type != THREAD_LOCAL_REGULAR && type != THREAD_LOCAL_ZEROFILL) continue;
			if (!thread_values.start || data < thread_values.start) thread_values.start = data;
			if (end > thread_values.end) thread_values.end = end;
		}
	}
}

static int in_section(struct image image, const unsigned char *p, uint32_t type) {
	FOR_EACH_COMMAND(image, c) {
		for (uint32_t i = 0; u32(c) == LC_SEGMENT_64 && i < u32(c + 64); i++) {
			const unsigned char *section = c + SEGMENT_COMMAND_BYTES + SECTION_BYTES * i;
			uint64_t offset = p - image.base - u64(section + 32);
			if ((u32(section + 64) & 0xff) == type && offset < u64(section + 40)) return 1;
		}
	}
	return 0;
}

static void *bind(struct image image, const unsigned char *p, const char *name) {
	if (in_section(image, p, THREAD_LOCAL_VARIABLES)) return NULL;
	if (!in_section(image, p, THREAD_LOCAL_VARIABLE_POINTERS)) return lookup(name);
	struct thread_descriptor *d = calloc(1, sizeof *d);
	d->getter = thread_var_getter;
	d->name = name;
	return d;
}

static void apply_fixups(struct image image, const unsigned char *header) {
	const unsigned char *starts = header + u32(header + 4);
	const unsigned char *imports = header + u32(header + 8);
	const char *names = (const char *)header + u32(header + 12);
	if (u32(header + 20) != 1) fail("import format", "");
	for (uint32_t s = 0; s < u32(starts); s++) {
		uint32_t offset = u32(starts + 4 + 4 * s);
		if (!offset) continue;
		const unsigned char *segment = starts + offset;
		if (u16(segment + 6) != 2 && u16(segment + 6) != 6) fail("pointer format", "");
		for (uint16_t page = 0; page < u16(segment + 20); page++) {
			uint16_t start = u16(segment + 22 + 2 * page);
			if (start == CHAIN_END) continue;
			unsigned char *p = image.base + u64(segment + 8) + page * u16(segment + 4) + start;
			for (uint64_t next = 1; next; p += 4 * next) {
				uint64_t raw = u64(p), value;
				next = raw >> 51 & 0xfff;
				if (raw >> 63) {
					uint32_t import = u32(imports + 4 * (raw & 0xffffff));
					value = (uint64_t)bind(image, p, names + (import >> 9)) + (raw >> 24 & 0xff);
				} else {
					value = (uint64_t)image.base + (raw & 0xfffffffffULL) + ((raw >> 36 & 0xff) << 56);
				}
				memcpy(p, &value, 8);
			}
		}
	}
}

static void run_initializers(struct image image) {
	typedef void initializer(int, char **, char **, char **);
	char *none[] = { NULL };
	FOR_EACH_COMMAND(image, c) {
		if (u32(c) != LC_SEGMENT_64) continue;
		for (uint32_t i = 0; i < u32(c + 64); i++) {
			const unsigned char *section = c + SEGMENT_COMMAND_BYTES + SECTION_BYTES * i;
			const unsigned char *data = image.base + u64(section + 32);
			uint64_t bytes = u64(section + 40);
			uint32_t type = u32(section + 64) & 0xff;
			for (uint64_t at = 0; type == MOD_INIT_FUNC_POINTERS && at < bytes; at += 8)
				((initializer *)u64(data + at))(0, none, none, none);
			for (uint64_t at = 0; type == INIT_FUNC_OFFSETS && at < bytes; at += 4)
				((initializer *)(image.base + u32(data + at)))(0, none, none, none);
		}
	}
}

static struct image load_image(const char *path) {
	struct image image = { calloc(1, IMAGE_BYTES), NULL };
	int fd = open(path, O_RDONLY);
	if (fd < 0 || read(fd, image.file, IMAGE_BYTES) <= 0) fail("cannot read", path);
	close(fd);
	image.base = mmap(NULL, IMAGE_BYTES, PROT_READ | PROT_WRITE,
	                  MAP_PRIVATE | MAP_ANONYMOUS | MAP_32BIT, -1, 0);
	FOR_EACH_COMMAND(image, c)
		if (u32(c) == LC_SEGMENT_64)
			memcpy(image.base + u64(c + 24), image.file + u64(c + 40), u64(c + 48));
	FOR_EACH_COMMAND(image, c)
		if (u32(c) == LC_DYLD_CHAINED_FIXUPS)
			apply_fixups(image, image.file + u32(c + 8));
	prepare_thread_vars(image);
	FOR_EACH_COMMAND(image, c)
		if (u32(c) == LC_SEGMENT_64 && u64(c + 32))
			mprotect(image.base + u64(c + 24), u64(c + 32), u32(c + 60) & 7);
	run_initializers(image);
	return image;
}

static void *find_symbol(struct image image, const char *name) {
	FOR_EACH_COMMAND(image, c) {
		if (u32(c) != LC_SYMTAB) continue;
		for (uint32_t i = 0; i < u32(c + 12); i++) {
			const unsigned char *symbol = image.file + u32(c + 8) + NLIST_BYTES * i;
			const char *found = (const char *)image.file + u32(c + 16) + u32(symbol);
			if ((symbol[4] & 0xf) == 0xf && found[0] == '_' && !strcmp(found + 1, name))
				return image.base + u64(symbol + 8);
		}
	}
	fail("missing export", name);
	return NULL;
}
