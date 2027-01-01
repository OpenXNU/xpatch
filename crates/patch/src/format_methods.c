/* Methods with a format string have variants that take a `va_list`, as `printf` has `vprintf`. Some
 * of them are only available for new strings. */
#define SEND(result, ...) ((result (*)(void *, void *, ##__VA_ARGS__))xp_format_send)
extern void xp_format_send(void) __asm__(SYMBOL("objc_msgSend"));
extern void *xp_format_selector(const char *name) __asm__(SYMBOL("sel_registerName"));
extern void *xp_format_class(const char *name) __asm__(SYMBOL("objc_getClass"));

static void *xp_new_string(void *class, void *format, void *locale, va_list args) {
	void *text = SEND(void *)(class, xp_format_selector("alloc"));
	void *init = xp_format_selector("initWithFormat:locale:arguments:");
	text = SEND(void *, void *, void *, va_list)(text, init, format, locale, args);
	return SEND(void *)(text, xp_format_selector("autorelease"));
}
static void *xp_new_text(void *format, va_list args) {
	return xp_new_string(xp_format_class("NSString"), format, 0, args);
}
static void *xp_object_format(void) {
	void *with_text = xp_format_selector("stringWithUTF8String:");
	return SEND(void *, const char *)(xp_format_class("NSString"), with_text, "%@");
}
#define FORMAT_METHOD __attribute__((visibility("hidden")))
FORMAT_METHOD void *xpatch_stringWithFormatv(void *self, void *selector, void *format, va_list args) {
	return xp_new_string(self, format, 0, args);
}
FORMAT_METHOD void *xpatch_localizedStringWithFormatv(void *self, void *selector, void *format, va_list args) {
	void *locale = SEND(void *)(xp_format_class("NSLocale"), xp_format_selector("currentLocale"));
	return xp_new_string(self, format, locale, args);
}
FORMAT_METHOD void *xpatch_initWithFormatv(void *self, void *selector, void *format, va_list args) {
	return SEND(void *, void *, va_list)(self, xp_format_selector("initWithFormat:arguments:"), format, args);
}
FORMAT_METHOD void *xpatch_initWithFormat_localev(void *self, void *selector, void *format, void *locale, va_list args) {
	void *init = xp_format_selector("initWithFormat:locale:arguments:");
	return SEND(void *, void *, void *, va_list)(self, init, format, locale, args);
}
FORMAT_METHOD void *xpatch_stringByAppendingFormatv(void *self, void *selector, void *format, va_list args) {
	void *append = xp_format_selector("stringByAppendingString:");
	return SEND(void *, void *)(self, append, xp_new_text(format, args));
}
FORMAT_METHOD void xpatch_appendFormatv(void *self, void *selector, void *format, va_list args) {
	SEND(void, void *)(self, xp_format_selector("appendString:"), xp_new_text(format, args));
}
FORMAT_METHOD void *xpatch_predicateWithFormatv(void *self, void *selector, void *format, va_list args) {
	return SEND(void *, void *, va_list)(self, xp_format_selector("predicateWithFormat:arguments:"), format, args);
}
FORMAT_METHOD void *xpatch_expressionWithFormatv(void *self, void *selector, void *format, va_list args) {
	return SEND(void *, void *, va_list)(self, xp_format_selector("expressionWithFormat:arguments:"), format, args);
}
FORMAT_METHOD void xpatch_raise_formatv(void *self, void *selector, void *name, void *format, va_list args) {
	SEND(void, void *, void *, va_list)(self, xp_format_selector("raise:format:arguments:"), name, format, args);
}
FORMAT_METHOD void xpatch_handleFailureInMethodv(void *self, void *selector, void *method, void *object, void *file, long line, void *format, va_list args) {
	void *text = xp_new_text(format, args), *percent = xp_object_format();
	((void (*)(void *, void *, void *, void *, void *, long, void *, ...))xp_format_send)(self, selector, method, object, file, line, percent, text);
}
FORMAT_METHOD void xpatch_handleFailureInFunctionv(void *self, void *selector, void *function, void *file, long line, void *format, va_list args) {
	void *text = xp_new_text(format, args), *percent = xp_object_format();
	((void (*)(void *, void *, void *, void *, long, void *, ...))xp_format_send)(self, selector, function, file, line, percent, text);
}
FORMAT_METHOD void *xpatch_initWithValidatedFormatv(void *self, void *selector, void *format, void *specifiers, void *error, va_list args) {
	void *init = xp_format_selector("initWithValidatedFormat:validFormatSpecifiers:arguments:error:");
	return SEND(void *, void *, void *, va_list, void *)(self, init, format, specifiers, args, error);
}
FORMAT_METHOD void *xpatch_initWithValidatedFormat_localev(void *self, void *selector, void *format, void *specifiers, void *locale, void *error, va_list args) {
	void *init = xp_format_selector("initWithValidatedFormat:validFormatSpecifiers:locale:arguments:error:");
	return SEND(void *, void *, void *, void *, va_list, void *)(self, init, format, specifiers, locale, args, error);
}
FORMAT_METHOD void *xpatch_stringWithValidatedFormatv(void *self, void *selector, void *format, void *specifiers, void *error, va_list args) {
	void *text = SEND(void *)(self, xp_format_selector("alloc"));
	text = xpatch_initWithValidatedFormatv(text, 0, format, specifiers, error, args);
	return SEND(void *)(text, xp_format_selector("autorelease"));
}
FORMAT_METHOD void *xpatch_localizedStringWithValidatedFormatv(void *self, void *selector, void *format, void *specifiers, void *error, va_list args) {
	void *locale = SEND(void *)(xp_format_class("NSLocale"), xp_format_selector("currentLocale"));
	void *text = SEND(void *)(self, xp_format_selector("alloc"));
	text = xpatch_initWithValidatedFormat_localev(text, 0, format, specifiers, locale, error, args);
	return SEND(void *)(text, xp_format_selector("autorelease"));
}
