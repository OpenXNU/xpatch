extern void *dlopen(const char *path, int mode);
extern void *dlsym(void *handle, const char *name);
extern uint32_t xp_task_self __asm__("_mach_task_self_");
extern int xp_vm_protect(uint32_t task, uintptr_t address, uintptr_t size, int set_maximum, int protection) __asm__("_vm_protect");
extern int xp_find_region(uint32_t task, uintptr_t *address, uintptr_t *size, uint32_t *depth, int *info, uint32_t *count) __asm__("_vm_region_recurse_64");
extern void xp_lock(uint32_t *lock) __asm__("_os_unfair_lock_lock");
extern void xp_unlock(uint32_t *lock) __asm__("_os_unfair_lock_unlock");
enum { LOAD_LAZY = 1, WRITABLE_COPY = 0x13, REGION_INFO_WORDS = 32, INNERMOST_REGION = 1024 };
struct xp_lazy_library {
	const char *path;
	_Atomic uint32_t *flag;
	void *_Atomic *pointers;
	const char *const *names;
};
extern const struct xp_lazy_library xp_lazy_libraries[];

/* The pointers are in constant data, which is read-only in a shared cache. */
static void xp_store_pointers(const struct xp_lazy_library *library, void *handle) {
	static uint32_t lock;
	size_t count = 0;
	while (library->names[count]) count++;
	const uintptr_t start = (uintptr_t)library->pointers, bytes = count * sizeof(void *);
	uintptr_t region = start, region_bytes;
	uint32_t depth = INNERMOST_REGION, words = REGION_INFO_WORDS;
	int info[REGION_INFO_WORDS];
	xp_lock(&lock);
	const int failed = xp_find_region(xp_task_self, &region, &region_bytes, &depth, info, &words);
	xp_vm_protect(xp_task_self, start, bytes, 0, WRITABLE_COPY);
	for (size_t i = 0; i < count; i++)
		library->pointers[i] = dlsym(handle, library->names[i]);
	if (!failed) xp_vm_protect(xp_task_self, start, bytes, 0, info[0]);
	xp_unlock(&lock);
}

/* dyld would look for a load command in the original library. */
void __xpatch_lazy_load(void *flag, const void *header) {
	const struct xp_lazy_library *library = xp_lazy_libraries;
	while (library->flag != flag) library++;
	void *const handle = dlopen(library->path, LOAD_LAZY);
	if (handle) xp_store_pointers(library, handle);
	*library->flag = 1;
}
