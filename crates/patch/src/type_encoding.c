/* Compares the types of methods. Names and the targets of pointers do not matter, and integers of the
 * same size are the same. `BOOL` has another type on x86_64. */
static const char *xp_skip_group(const char *text, char open, char close) {
	int depth = 0;
	do {
		if (*text == open) depth++;
		if (*text == close) depth--;
	} while (*text && (text++, depth));
	return text;
}
static const char *xp_skip_object(const char *text) {
	if (*text == '?') text++;
	if (*text == '<') return xp_skip_group(text, '<', '>');
	if (*text == '"') while (*++text && *text != '"');
	return *text == '"' ? text + 1 : text;
}
static int xp_is_qualifier(char c) {
	return c == 'r' || c == 'n' || c == 'N' || c == 'o' || c == 'O' || c == 'R' || c == 'V' || c == 'A';
}
static const char *xp_skip_type(const char *text) {
	while (*text == '^' || xp_is_qualifier(*text)) text++;
	switch (*text) {
	case '{': return xp_skip_group(text, '{', '}');
	case '(': return xp_skip_group(text, '(', ')');
	case '[': return xp_skip_group(text, '[', ']');
	case '@': return xp_skip_object(text + 1);
	case 0: return text;
	default: return text + 1;
	}
}
static int xp_next_type(const char **position) {
	const char *text = *position;
	while (xp_is_qualifier(*text) || *text == '+' || *text == '-' || (*text >= '0' && *text <= '9')) text++;
	int c = *text;
	if (c) text++;
	switch (c) {
	case '^': text = xp_skip_type(text); c = 'q'; break;
	case '@': text = xp_skip_object(text); c = 'q'; break;
	case '*': case '#': case ':': case 'Q': c = 'q'; break;
	case 'I': case 'l': case 'L': c = 'i'; break;
	case 'S': c = 's'; break;
	case 'B': case 'C': c = 'c'; break;
	case '{': case '(':
		while (*text && *text != '=') text++;
		if (*text) text++;
		break;
	case '[':
		for (c = 0; *text >= '0' && *text <= '9'; text++) c = c * 10 + *text - '0';
		c = -1 - c;
		break;
	}
	*position = text;
	return c;
}
static int xp_same_types(const char *a, const char *b) {
	int next;
	while ((next = xp_next_type(&a)) == xp_next_type(&b))
		if (!next) return 1;
	return 0;
}
