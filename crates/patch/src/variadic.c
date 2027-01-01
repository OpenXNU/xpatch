static inline const char *xp_find_long_double(const char *p) {
	while (p && (p = __builtin_strchr(p, '%'))) {
		p++;
		while (*p && __builtin_strchr("0123456789$ #+-'*.", *p)) p++;
		if (*p == 'L' && p[1] && __builtin_strchr("aAeEfFgG", p[1])) return p;
		if (*p == '[') {
			p += p[1] == '^' ? 2 : 1;
			if (*p == ']') p++;
			while (*p && *p != ']') p++;
		}
		if (*p) p++;
	}
	return 0;
}
static inline size_t xp_format_bytes(const char *format) {
	return xp_find_long_double(format) ? __builtin_strlen(format) + 1 : 1;
}
/* arm64 code passes a double where the format string says long double. */
static inline const char *xp_use_double(const char *format, char *copy) {
	const char *p = xp_find_long_double(format);
	if (!p) return format;
	__builtin_strcpy(copy, format);
	for (; p; p = xp_find_long_double(p)) {
		copy[p - format] = 'l';
		p++;
	}
	return copy;
}

enum { XP_INTEGER_ARG, XP_DOUBLE_ARG, XP_LONG_DOUBLE_ARG };
struct xp_arg_list { uint8_t *kinds; size_t next, count; };
static inline void xp_add_arg(struct xp_arg_list *list, size_t position, uint8_t kind) {
	if (!position) position = ++list->next;
	if (position > list->count) list->count = position;
	if (list->kinds) list->kinds[position - 1] = kind;
}
static inline const char *xp_read_number(const char *p, size_t *number) {
	for (*number = 0; *p >= '0' && *p <= '9'; p++) *number = *number * 10 + (*p - '0');
	return p;
}
static size_t xp_list_args(const char *p, uint8_t *kinds) {
	struct xp_arg_list list = { kinds, 0, 0 };
	while (p && (p = __builtin_strchr(p, '%'))) {
		size_t number, position = 0;
		int is_long_double = 0;
		const char *end = xp_read_number(++p, &number);
		if (*end == '$') {
			position = number;
			p = end + 1;
		}
		for (; *p && __builtin_strchr("0123456789 #+-'.*hljztqL", *p); p++) {
			if (*p == 'L') is_long_double = 1;
			if (*p != '*') continue;
			end = xp_read_number(p + 1, &number);
			if (*end == '$') p = end;
			else number = 0;
			xp_add_arg(&list, number, XP_INTEGER_ARG);
		}
		if (!*p) break;
		if (__builtin_strchr("aAeEfFgG", *p))
			xp_add_arg(&list, position, is_long_double ? XP_LONG_DOUBLE_ARG : XP_DOUBLE_ARG);
		else if (*p != '%' && *p != 'm')
			xp_add_arg(&list, position, XP_INTEGER_ARG);
		p++;
	}
	return list.count;
}
static inline void xp_read_printf_args(uint64_t *words, size_t count, const uint8_t *kinds, va_list args) {
	for (size_t i = 0; i < count; i++) {
		double value;
		if (kinds[i] == XP_INTEGER_ARG) {
			words[i] = va_arg(args, uint64_t);
			continue;
		}
		value = kinds[i] == XP_DOUBLE_ARG ? va_arg(args, double) : (double)va_arg(args, long double);
		__builtin_memcpy(&words[i], &value, sizeof(value));
	}
}
static inline void xp_read_integer_args(uint64_t *words, size_t count, va_list args) {
	for (size_t i = 0; i < count; i++) words[i] = va_arg(args, uint64_t);
}
/* All of them are pointers. The number can be too high, but reading more does no harm. */
static inline size_t xp_count_scanf_args(const char *format) {
	if (xp_find_long_double(format)) __builtin_trap();
	return xp_list_args(format, 0);
}
static inline size_t xp_count_until_null(va_list args) {
	size_t count = 1;
	va_list copy;
	va_copy(copy, args);
	while (va_arg(copy, void *)) count++;
	va_end(copy);
	return count;
}

/* Apple's arm64 puts all optional arguments on the stack in words of eight bytes. The offsets
 * tell `va_arg` that the registers are used up, so it takes everything from there. */
struct xp_va_list { unsigned gp_offset, fp_offset; void *overflow, *saved; };
_Static_assert(sizeof(struct xp_va_list) == sizeof(va_list), "va_list layout");
static inline void xp_set_va_list(va_list list, void *args) {
	const struct xp_va_list value = { 48, 176, args, 0 };
	__builtin_memcpy(list, &value, sizeof(value));
}
/* The arguments of a list from `xp_set_va_list`. Lists of x86_64 code always have saved registers. */
static inline void *xp_arm64_list(const void *list) {
	struct xp_va_list value;
	__builtin_memcpy(&value, list, sizeof(value));
	return value.saved ? 0 : value.overflow;
}
static inline uint64_t xp_stack_word(struct xpatch_cpu *cpu, unsigned offset, unsigned index) {
	return cpu->sp ? ((uint64_t *)(cpu->sp + offset))[index] : 0;
}

enum { XP_MAX_DIRECT_REST = 32 };
struct xp_direct_args { uint64_t ints[6]; double doubles[8]; uint64_t rest[XP_MAX_DIRECT_REST]; };
static inline size_t xp_count_words(const uint64_t *words) {
	size_t count = 0;
	while (words[count++]) {}
	return count;
}
static inline void xp_split_args(struct xp_direct_args *args, size_t max_ints, size_t max_doubles,
                              size_t count, const char *format, const uint64_t *words) {
	uint8_t kinds[count + 1];
	size_t ints = 0, doubles = 0, rest = 0;
	__builtin_memset(kinds, XP_INTEGER_ARG, sizeof(kinds));
	if (format) xp_list_args(format, kinds);
	for (size_t i = 0; i < count; i++) {
		if (kinds[i] == XP_INTEGER_ARG && ints < max_ints) {
			args->ints[ints++] = words[i];
		} else if (kinds[i] != XP_INTEGER_ARG && doubles < max_doubles) {
			__builtin_memcpy(&args->doubles[doubles++], &words[i], sizeof(double));
		} else {
			if (rest == XP_MAX_DIRECT_REST) __builtin_trap();
			args->rest[rest++] = words[i];
		}
	}
}
