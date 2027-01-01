/* A method in another translated file gets all registers. Its types may differ from the ones that
 * are expected, and are not known at all if the message is forwarded. */
extern void *xp_object_class(void *object) __asm__(SYMBOL("object_getClass"));
extern void *xp_parent_class(void *class) __asm__(SYMBOL("class_getSuperclass"));
extern uintptr_t xp_implementation(void *class, void *selector) __asm__(SYMBOL("class_getMethodImplementation"));
extern const uint8_t xp_forward[] __asm__(SYMBOL("_objc_msgForward"));
extern const uint8_t xp_forward_registers[] __asm__(SYMBOL("_CF_forwarding_prep_0")) __attribute__((weak_import));

/* Returns 0 if the method is not translated. */
static int xp_send_registers(struct xpatch_cpu *cpu, int is_super) {
	void *object = (void *)cpu->x[0];
	if (!object) return 0;
	void *class;
	if (is_super) {
		void *const *super = object;
		object = super[0];
		class = xp_parent_class(super[1]);
	} else {
		class = xp_object_class(object);
	}
	uintptr_t function = xp_implementation(class, (void *)cpu->x[1]);
	if (function == (uintptr_t)xp_forward) function = (uintptr_t)xp_forward_registers;
	if (!function) return 0;
	uint64_t receiver = cpu->x[0];
	cpu->x[0] = (uintptr_t)object;
	cpu->x[18] = 0;
	if (xp_call_translated(cpu, function)) return 1;
	cpu->x[0] = receiver;
	return 0;
}
