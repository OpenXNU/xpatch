/* Format strings that are objects. These functions work for `NSString` and `CFStringRef`, which only
 * exist if CoreFoundation does. */
enum { XP_UTF8 = 0x08000100 };
extern long xp_string_length(const void *string) __asm__(SYMBOL("CFStringGetLength")) __attribute__((weak_import));
extern long xp_string_max_bytes(long length, unsigned encoding) __asm__(SYMBOL("CFStringGetMaximumSizeForEncoding")) __attribute__((weak_import));
extern bool xp_string_copy(const void *string, char *out, long bytes, unsigned encoding) __asm__(SYMBOL("CFStringGetCString")) __attribute__((weak_import));
extern void *xp_string_new(void *allocator, const char *text, unsigned encoding) __asm__(SYMBOL("CFStringCreateWithCString")) __attribute__((weak_import));
extern void *xp_string_autorelease(void *string) __asm__(SYMBOL("CFAutorelease")) __attribute__((weak_import));

static char *xp_copy_text(const void *format) {
	if (!format) return 0;
	long bytes = xp_string_max_bytes(xp_string_length(format), XP_UTF8) + 1;
	char *text = __builtin_malloc(bytes);
	if (text && xp_string_copy(format, text, bytes, XP_UTF8)) return text;
	__builtin_free(text);
	return 0;
}
static void *xp_use_double_in_object(void *format) {
	char *text = xp_copy_text(format), *copy = text ? __builtin_strdup(text) : 0;
	if (copy && xp_use_double(text, copy) == copy)
		format = xp_string_autorelease(xp_string_new(0, copy, XP_UTF8));
	__builtin_free(text);
	__builtin_free(copy);
	return format;
}
static size_t xp_list_object_args(const void *format, uint8_t *kinds) {
	char *text = xp_copy_text(format);
	size_t count = xp_list_args(text, kinds);
	__builtin_free(text);
	return count;
}
