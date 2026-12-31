/* The selector is not always known when the library is translated, and classes can use the same one for
 * methods with other types. This finds the methods that need a conversion. */
struct xp_typed_send {
	void *const *selector;
	void (*to_object)(struct xpatch_cpu *cpu);
	void (*to_super)(struct xpatch_cpu *cpu);
	const char *types; /* Null if all methods with this selector have the same ones. */
};
struct xp_super { void *object, *class; };
extern const struct xp_typed_send __xpatch_typed_sends[TYPED_SENDS];
extern void xp_send(void) __asm__(SYMBOL("objc_msgSend"));
extern void xp_send_super(void) __asm__(SYMBOL("objc_msgSendSuper2"));

/* Selectors are unique pointers, so their addresses spread well. */
enum { SELECTOR_CACHE = 1024, SELECTOR_SHIFT = 3, FLOAT_RESULTS = 4 };

#ifdef SEND_VARIANTS
extern void *xp_class_of(void *object) __asm__(SYMBOL("object_getClass"));
extern void *xp_superclass(void *class) __asm__(SYMBOL("class_getSuperclass"));
extern void *xp_method(void *class, void *selector) __asm__(SYMBOL("class_getInstanceMethod"));
extern const char *xp_method_types(void *method) __asm__(SYMBOL("method_getTypeEncoding"));

/* Returns null if the method needs no conversion. */
static const struct xp_typed_send *xp_find_variant(const struct xp_typed_send *send, void *class) {
	void *const selector = *send->selector, *method = xp_method(class, selector);
	const char *types = method ? xp_method_types(method) : 0;
	if (!types) return 0;
	for (; send < __xpatch_typed_sends + TYPED_SENDS && *send->selector == selector; send++)
		if (xp_same_types(types, send->types)) return send;
	return 0;
}
#endif

static int xp_send_typed(struct xpatch_cpu *cpu, uintptr_t function) {
	static const struct xp_typed_send *_Atomic typed[SELECTOR_CACHE];
	static void *_Atomic untyped[SELECTOR_CACHE];
	/* LLVM knows two names for objc_msgSend and assumes that their addresses are different. */
	__asm__("" : "+r"(function));
	int is_super = function == (uintptr_t)xp_send_super;
	if (!is_super && function != (uintptr_t)xp_send)
		return 0;
	void *selector = (void *)cpu->x[1];
	size_t slot = (cpu->x[1] >> SELECTOR_SHIFT) % SELECTOR_CACHE;
	if (atomic_load_explicit(&untyped[slot], memory_order_relaxed) == selector)
		return 0;
	const struct xp_typed_send *send = atomic_load_explicit(&typed[slot], memory_order_relaxed);
	if (!send || *send->selector != selector) {
		size_t i = 0;
		while (i < TYPED_SENDS && *__xpatch_typed_sends[i].selector != selector) i++;
		if (i == TYPED_SENDS) {
			atomic_store_explicit(&untyped[slot], selector, memory_order_relaxed);
			return 0;
		}
		send = &__xpatch_typed_sends[i];
		atomic_store_explicit(&typed[slot], send, memory_order_relaxed);
	}
#ifdef SEND_VARIANTS
	void *object = (void *)cpu->x[0];
	if (send->types && !object) {
		/* The caller clears results in memory itself. */
		cpu->x[0] = cpu->x[1] = 0;
		__builtin_memset(cpu->v, 0, FLOAT_RESULTS * sizeof(cpu->v[0]));
		return 1;
	}
	if (send->types) {
		void *class = is_super ? xp_superclass(((struct xp_super *)object)->class) : xp_class_of(object);
		send = xp_find_variant(send, class);
		if (!send) return 0;
	}
#endif
	(is_super ? send->to_super : send->to_object)(cpu);
	return 1;
}
