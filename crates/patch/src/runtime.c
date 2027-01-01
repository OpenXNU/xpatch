extern const uint8_t __xpatch_entries[];
void __xpatch_call_native(struct xpatch_cpu *cpu, uintptr_t function);
#ifdef POINTER_TYPES
static int xp_call_typed(struct xpatch_cpu *cpu, uintptr_t function);
#endif
#ifdef TYPED_SENDS
static int xp_send_typed(struct xpatch_cpu *cpu, uintptr_t function);
#endif

#ifdef SWIFT
enum { STACK_LAYOUT = 18, STACK_WORDS = 8 };
struct __attribute__((packed)) xp_unaligned { uint64_t word; };

/* Gives each stack argument eight bytes. */
static void xp_unpack_stack(struct xpatch_cpu *cpu, uint64_t words[STACK_WORDS]) {
	uint64_t slots = cpu->x[STACK_LAYOUT];
	for (int i = 0; i < STACK_WORDS && slots; i++, slots &= slots - 1)
		words[i] = ((const struct xp_unaligned *)(cpu->sp + __builtin_ctzll(slots)))->word;
	cpu->sp = (uintptr_t)words;
}
#endif

/* An entry of a translated file: `movl $index, %r11d`, a jump and the mark. */
struct __attribute__((packed)) xp_entry {
	uint16_t move;
	uint32_t index;
	uint8_t jump[5];
	char mark[sizeof(ENTRY_MARK) - 1];
};
_Static_assert(sizeof(struct xp_entry) == ENTRY_BYTES, "size of an entry");
enum { MOVE_TO_R11D = 0xbb41 };
typedef void xp_cpu_function(struct xpatch_cpu *cpu);

/* Functions of other translated files get all registers too, so their types do not matter. */
static int xp_call_other_file(struct xpatch_cpu *cpu, uintptr_t function) {
	const struct xp_entry *entry = (const struct xp_entry *)function;
	if (function % ENTRY_BYTES || entry->move != MOVE_TO_R11D) return 0;
	/* Not `memcmp`, because the file may not be linked with the library that has it. */
	for (size_t i = 0; i < sizeof(entry->mark); i++)
		if (entry->mark[i] != ENTRY_MARK[i]) return 0;
	const struct xp_entry *table = entry - entry->index;
	xp_cpu_function *const *functions = ((xp_cpu_function *const *(*)(void))(table - 1))();
	functions[entry->index](cpu);
	return 1;
}

static int xp_call_translated(struct xpatch_cpu *cpu, uintptr_t function) {
	uintptr_t offset = function - (uintptr_t)__xpatch_entries;
	if (offset >= ENTRY_COUNT * ENTRY_BYTES) return xp_call_other_file(cpu, function);
	__xpatch_cpu_functions[offset / ENTRY_BYTES](cpu);
	return 1;
}

/* Translated functions get all registers. Nothing is known about the arguments of a native
 * function, so it gets every register that could hold one, and the first stack arguments. */
void __xpatch_call(struct xpatch_cpu *cpu, uintptr_t function) {
	if (function - (uintptr_t)__xpatch_text < TEXT_BYTES)
		__builtin_trap();
	if (xp_call_translated(cpu, function)) return;
#ifdef POINTER_TYPES
	if (xp_call_typed(cpu, function)) return;
#endif
#ifdef TYPED_SENDS
	if (xp_send_typed(cpu, function)) return;
#endif
#ifdef SWIFT
	uint64_t words[STACK_WORDS];
	if (cpu->x[STACK_LAYOUT]) xp_unpack_stack(cpu, words);
#endif
	__xpatch_call_native(cpu, function);
}

/* Called from native code with the index of the function in r11. */
__asm__(
	".text\n"
	".globl " SYMBOL("__xpatch_enter") "\n"
	SYMBOL("__xpatch_enter") ":\n"
	".cfi_startproc\n"
#ifdef POINTER_TYPES
	"leaq " SYMBOL("__xpatch_typed_entries") "(%rip), %r10\n"
	"cmpq $0, (%r10,%r11,8)\n"
	"jne 1f\n"
#endif
	"pushq %rbp\n"
	".cfi_def_cfa_offset 16\n"
	".cfi_offset %rbp, -16\n"
	"movq %rsp, %rbp\n"
	".cfi_def_cfa_register %rbp\n"
	"subq $768, %rsp\n"
#ifdef SWIFT
	"movq %rax, 64(%rsp)\n"
	"movq $" STRING(NATIVE_LAYOUT) ", 144(%rsp)\n"
#endif
	"movq %rdi, 0(%rsp)\n"
	"movq %rsi, 8(%rsp)\n"
	"movq %rdx, 16(%rsp)\n"
	"movq %rcx, 24(%rsp)\n"
	"movq %r8, 32(%rsp)\n"
	"movq %r9, 40(%rsp)\n"
	"movq 16(%rbp), %rax\n"
	"movq %rax, 48(%rsp)\n"
	"movq 24(%rbp), %rax\n"
	"movq %rax, 56(%rsp)\n"
	"leaq 32(%rbp), %rax\n"
	"movq %rax, 248(%rsp)\n"
#ifdef SWIFT
	"movq %r13, 160(%rsp)\n"
	"movq %r12, 168(%rsp)\n"
	"movq %r14, 176(%rsp)\n"
#endif
	"movups %xmm0, 256(%rsp)\n"
	"movups %xmm1, 272(%rsp)\n"
	"movups %xmm2, 288(%rsp)\n"
	"movups %xmm3, 304(%rsp)\n"
	"movups %xmm4, 320(%rsp)\n"
	"movups %xmm5, 336(%rsp)\n"
	"movups %xmm6, 352(%rsp)\n"
	"movups %xmm7, 368(%rsp)\n"
	"movq %rsp, %rdi\n"
	"leaq " SYMBOL("__xpatch_cpu_functions") "(%rip), %rax\n"
	"callq *(%rax,%r11,8)\n"
	"movq (%rsp), %rax\n"
	"movq 8(%rsp), %rdx\n"
#ifdef SWIFT
	"movq 16(%rsp), %rcx\n"
	"movq 24(%rsp), %r8\n"
	"movq 168(%rsp), %r12\n"
	"movups 288(%rsp), %xmm2\n"
	"movups 304(%rsp), %xmm3\n"
#endif
	"movups 256(%rsp), %xmm0\n"
	"movups 272(%rsp), %xmm1\n"
	"leave\n"
	".cfi_def_cfa %rsp, 8\n"
	"retq\n"
#ifdef POINTER_TYPES
	".cfi_def_cfa %rsp, 8\n"
	"1:\n"
	"pushq %rbp\n"
	".cfi_def_cfa_offset 16\n"
	".cfi_offset %rbp, -16\n"
	"movq %rsp, %rbp\n"
	".cfi_def_cfa_register %rbp\n"
	"subq $192, %rsp\n"
	"movq %rdi, 0(%rsp)\n"
	"movq %rsi, 8(%rsp)\n"
	"movq %rdx, 16(%rsp)\n"
	"movq %rcx, 24(%rsp)\n"
	"movq %r8, 32(%rsp)\n"
	"movq %r9, 40(%rsp)\n"
	"movq %rax, 48(%rsp)\n"
	"movups %xmm0, 64(%rsp)\n"
	"movups %xmm1, 80(%rsp)\n"
	"movups %xmm2, 96(%rsp)\n"
	"movups %xmm3, 112(%rsp)\n"
	"movups %xmm4, 128(%rsp)\n"
	"movups %xmm5, 144(%rsp)\n"
	"movups %xmm6, 160(%rsp)\n"
	"movups %xmm7, 176(%rsp)\n"
	"movq %r11, %rdi\n"
	"callq " SYMBOL("__xpatch_enter_typed") "\n"
	"movq %rax, %r11\n"
	"movq 0(%rsp), %rdi\n"
	"movq 8(%rsp), %rsi\n"
	"movq 16(%rsp), %rdx\n"
	"movq 24(%rsp), %rcx\n"
	"movq 32(%rsp), %r8\n"
	"movq 40(%rsp), %r9\n"
	"movq 48(%rsp), %rax\n"
	"movups 64(%rsp), %xmm0\n"
	"movups 80(%rsp), %xmm1\n"
	"movups 96(%rsp), %xmm2\n"
	"movups 112(%rsp), %xmm3\n"
	"movups 128(%rsp), %xmm4\n"
	"movups 144(%rsp), %xmm5\n"
	"movups 160(%rsp), %xmm6\n"
	"movups 176(%rsp), %xmm7\n"
	"leave\n"
	".cfi_def_cfa %rsp, 8\n"
	"jmpq *%r11\n"
#endif
	".cfi_endproc\n"
);

__asm__(
	".text\n"
	".globl " SYMBOL("__xpatch_call_native") "\n"
	SYMBOL("__xpatch_call_native") ":\n"
	".cfi_startproc\n"
	"pushq %rbp\n"
	".cfi_def_cfa_offset 16\n"
	".cfi_offset %rbp, -16\n"
	"movq %rsp, %rbp\n"
	".cfi_def_cfa_register %rbp\n"
	"pushq %rbx\n"
	".cfi_offset %rbx, -24\n"
#ifdef SWIFT
	"pushq %r12\n"
	".cfi_offset %r12, -32\n"
	"pushq %r13\n"
	".cfi_offset %r13, -40\n"
	"pushq %r14\n"
	".cfi_offset %r14, -48\n"
	"subq $80, %rsp\n"
#else
	"subq $88, %rsp\n"
#endif
	"movq %rdi, %rbx\n"
	"movq %rsi, %r11\n"
	"movq 248(%rbx), %rax\n"
	"testq %rax, %rax\n"
	"je 1f\n"
	"movq 0(%rax), %rcx\n"
	"movq %rcx, 16(%rsp)\n"
	"movq 8(%rax), %rcx\n"
	"movq %rcx, 24(%rsp)\n"
	"movq 16(%rax), %rcx\n"
	"movq %rcx, 32(%rsp)\n"
	"movq 24(%rax), %rcx\n"
	"movq %rcx, 40(%rsp)\n"
	"movq 32(%rax), %rcx\n"
	"movq %rcx, 48(%rsp)\n"
	"movq 40(%rax), %rcx\n"
	"movq %rcx, 56(%rsp)\n"
	"movq 48(%rax), %rcx\n"
	"movq %rcx, 64(%rsp)\n"
	"movq 56(%rax), %rcx\n"
	"movq %rcx, 72(%rsp)\n"
	"1:\n"
	"movq 48(%rbx), %rax\n"
	"movq %rax, (%rsp)\n"
	"movq 56(%rbx), %rax\n"
	"movq %rax, 8(%rsp)\n"
	"movups 256(%rbx), %xmm0\n"
	"movups 272(%rbx), %xmm1\n"
	"movups 288(%rbx), %xmm2\n"
	"movups 304(%rbx), %xmm3\n"
	"movups 320(%rbx), %xmm4\n"
	"movups 336(%rbx), %xmm5\n"
	"movups 352(%rbx), %xmm6\n"
	"movups 368(%rbx), %xmm7\n"
	"movq 0(%rbx), %rdi\n"
	"movq 8(%rbx), %rsi\n"
	"movq 16(%rbx), %rdx\n"
	"movq 24(%rbx), %rcx\n"
	"movq 32(%rbx), %r8\n"
	"movq 40(%rbx), %r9\n"
#ifdef SWIFT
	"movq 64(%rbx), %rax\n"
	"movq 160(%rbx), %r13\n"
	"movq 168(%rbx), %r12\n"
	"movq 176(%rbx), %r14\n"
	"callq *%r11\n"
	"movq %rcx, 16(%rbx)\n"
	"movq %r8, 24(%rbx)\n"
	"movq %r12, 168(%rbx)\n"
	"movups %xmm2, 288(%rbx)\n"
	"movups %xmm3, 304(%rbx)\n"
	"movq -16(%rbp), %r12\n"
	"movq -24(%rbp), %r13\n"
	"movq -32(%rbp), %r14\n"
#else
	"movl $8, %eax\n"
	"callq *%r11\n"
#endif
	"movq %rax, (%rbx)\n"
	"movq %rdx, 8(%rbx)\n"
	"movups %xmm0, 256(%rbx)\n"
	"movups %xmm1, 272(%rbx)\n"
	"movq -8(%rbp), %rbx\n"
	"leave\n"
	".cfi_def_cfa %rsp, 8\n"
	"retq\n"
	".cfi_endproc\n"
);
