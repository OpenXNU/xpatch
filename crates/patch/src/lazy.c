extern void *dlopen(const char *path, int mode);
extern void *dlsym(void *handle, const char *name);
enum { LOAD_LAZY = 1 };
struct xp_lazy_library {
	const char *path;
	_Atomic uint32_t *flag;
	void *_Atomic *pointers;
	const char *const *names;
};
extern const struct xp_lazy_library xp_lazy_libraries[];

/* dyld would look for a load command in the original library. */
void __xpatch_lazy_load(void *flag, const void *header) {
	const struct xp_lazy_library *library = xp_lazy_libraries;
	while (library->flag != flag) library++;
	void *const handle = dlopen(library->path, LOAD_LAZY);
	for (size_t i = 0; handle && library->names[i]; i++)
		library->pointers[i] = dlsym(handle, library->names[i]);
	*library->flag = 1;
}
