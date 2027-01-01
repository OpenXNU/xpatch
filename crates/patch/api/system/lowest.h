/* Functions of dyld, libsystem_kernel, libsystem_platform and compiler-rt that only other system
 * libraries use. Each declaration has a line of its own. */

typedef struct { void *memory; size_t size; } xp_section_info;
typedef struct { unsigned long kind; const void *value; } xp_conformance;
typedef struct { double real, imaginary; } xp_complex_double;
typedef struct { float real, imaginary; } xp_complex_float;

xp_section_info _dyld_lookup_section_info(const void *header, void *locations, int kind);
xp_conformance _dyld_find_protocol_conformance(const void *protocol, const void *metadata, const void *type);
xp_conformance _dyld_find_protocol_conformance_on_disk(const void *protocol, const void *metadata, const void *type, unsigned flags);
xp_conformance _dyld_find_foreign_type_protocol_conformance(const void *protocol, const char *name, size_t size);
xp_conformance _dyld_find_foreign_type_protocol_conformance_on_disk(const void *protocol, const char *name, size_t size, unsigned flags);
int __fcntl(int file, int command, ...);
int __fcntl_nocancel(int file, int command, ...);
int open_dprotected_np(const char *path, int flags, int protection, int protection_flags, ...);
int openat_dprotected_np(int directory, const char *path, int flags, int protection, int protection_flags, ...);
int guarded_open_np(const char *path, const unsigned long long *guard, unsigned guard_flags, int flags, ...);
int guarded_open_dprotected_np(const char *path, const unsigned long long *guard, unsigned guard_flags, int flags, int protection, int protection_flags, ...);
int vm_map(unsigned task, unsigned long *address, unsigned long size, unsigned long mask, int flags, unsigned object, unsigned long offset, int copy, int protection, int max_protection, unsigned inheritance);
void _simple_dprintf(int file, const char *format, ...) __attribute__((format(printf, 2, 3)));
void _simple_vdprintf(int file, const char *format, va_list args) __attribute__((format(printf, 2, 0)));
int _simple_sprintf(void *text, const char *format, ...) __attribute__((format(printf, 2, 3)));
int _simple_vsprintf(void *text, const char *format, va_list args) __attribute__((format(printf, 2, 0)));
int _simple_snprintf(char *text, size_t size, const char *format, ...) __attribute__((format(printf, 3, 4)));
int _simple_vsnprintf(char *text, size_t size, const char *format, va_list args) __attribute__((format(printf, 3, 0)));
void _os_log_simple(const void *header, unsigned char *uuid, unsigned char *cache_uuid, unsigned long cache, unsigned char type, const char *subsystem, const char *format, ...) __attribute__((format(printf, 7, 8)));
xp_complex_double __muldc3(double a, double b, double c, double d);
xp_complex_double __divdc3(double a, double b, double c, double d);
xp_complex_float __mulsc3(float a, float b, float c, float d);
xp_complex_float __divsc3(float a, float b, float c, float d);
