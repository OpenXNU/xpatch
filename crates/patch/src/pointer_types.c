/* Remembers the types of function pointers that go from native to translated code or back. They
 * are known from the C declarations of the functions that take or return the pointers. */
typedef void xp_call_function(struct xpatch_cpu *cpu, uintptr_t function);
struct xp_pointer_type {
	uintptr_t function;
	xp_call_function *_Atomic call;
	struct xp_pointer_type *next;
};
enum { XP_POINTER_TYPE_LISTS = 1024 };
static struct xp_pointer_type *_Atomic xp_pointer_types[XP_POINTER_TYPE_LISTS];

static struct xp_pointer_type *xp_find_pointer_type(uintptr_t function) {
	struct xp_pointer_type *p = xp_pointer_types[(function >> 4) % XP_POINTER_TYPE_LISTS];
	while (p && p->function != function) p = p->next;
	return p;
}
static void xp_learn_native(uintptr_t function, xp_call_function *call) {
	if (!function || function - (uintptr_t)__xpatch_entries < ENTRY_COUNT * ENTRY_BYTES) return;
	struct xp_pointer_type *p = xp_find_pointer_type(function);
	if (p) {
		p->call = call;
		return;
	}
	p = __builtin_malloc(sizeof(*p));
	if (!p) __builtin_trap();
	p->function = function;
	p->call = call;
	struct xp_pointer_type *_Atomic *list = &xp_pointer_types[(function >> 4) % XP_POINTER_TYPE_LISTS];
	p->next = *list;
	while (!atomic_compare_exchange_weak(list, &p->next, p)) {}
}
static int xp_call_typed(struct xpatch_cpu *cpu, uintptr_t function) {
	struct xp_pointer_type *p = xp_find_pointer_type(function);
	if (p) p->call(cpu, function);
	return p != 0;
}

__attribute__((used)) _Atomic uintptr_t __xpatch_typed_entries[ENTRY_COUNT + 1];
static _Thread_local uint64_t xp_entered;
static void xp_learn_entry(uintptr_t function, uintptr_t enter) {
	uintptr_t offset = function - (uintptr_t)__xpatch_entries;
	if (offset < ENTRY_COUNT * ENTRY_BYTES) __xpatch_typed_entries[offset / ENTRY_BYTES] = enter;
}
__attribute__((used)) uintptr_t __xpatch_enter_typed(uint64_t index) {
	xp_entered = index;
	return __xpatch_typed_entries[index];
}
