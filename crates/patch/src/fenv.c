/* The functions of <fenv.h> with the constants and structs of arm64. */

enum {
	XP_ROUND_UP = 0x400000,
	XP_ROUND_DOWN = 0x800000,
	XP_FLUSH = 0x1000000,
	NATIVE_ROUND_DOWN = 0x400,
	NATIVE_ROUND_UP = 0x800,
	NATIVE_FLUSH = 0x8040,
	NATIVE_FLAGS = 0x3d,
};
struct __xpatch_fenv { uint64_t flags, control; };

int fegetround(void);
int fesetround(int mode);
int feclearexcept(int flags);
int feraiseexcept(int flags);
int fetestexcept(int flags);

#define FENV __attribute__((visibility("hidden")))

static int xp_native_flags(int flags) { return (flags & 1) | (flags & 0x1e) << 1; }
static int xp_arm64_flags(int flags) { return (flags & 1) | (flags >> 1 & 0x1e); }

FENV int __xpatch_fegetround(void)
{
	int mode = fegetround();
	return (mode & NATIVE_ROUND_UP ? XP_ROUND_UP : 0) | (mode & NATIVE_ROUND_DOWN ? XP_ROUND_DOWN : 0);
}

FENV int __xpatch_fesetround(int mode)
{
	if (mode & ~(XP_ROUND_UP | XP_ROUND_DOWN)) return 1;
	return fesetround((mode & XP_ROUND_UP ? NATIVE_ROUND_UP : 0)
	                  | (mode & XP_ROUND_DOWN ? NATIVE_ROUND_DOWN : 0));
}

FENV int __xpatch_feclearexcept(int flags) { return feclearexcept(xp_native_flags(flags)); }
FENV int __xpatch_feraiseexcept(int flags) { return feraiseexcept(xp_native_flags(flags)); }
FENV int __xpatch_fetestexcept(int flags) { return xp_arm64_flags(fetestexcept(xp_native_flags(flags))); }

FENV int __xpatch_fegetexceptflag(unsigned short *out, int flags)
{
	*out = __xpatch_fetestexcept(flags);
	return 0;
}

FENV int __xpatch_fesetexceptflag(const unsigned short *in, int flags)
{
	feclearexcept(xp_native_flags(flags));
	__builtin_ia32_ldmxcsr(__builtin_ia32_stmxcsr() | xp_native_flags(*in & flags));
	return 0;
}

FENV int __xpatch_fegetenv(struct __xpatch_fenv *env)
{
	env->flags = xp_arm64_flags(fetestexcept(NATIVE_FLAGS));
	env->control = __xpatch_fegetround() | (__builtin_ia32_stmxcsr() & NATIVE_FLUSH ? XP_FLUSH : 0);
	return 0;
}

FENV int __xpatch_fesetenv(const struct __xpatch_fenv *env)
{
	struct __xpatch_fenv new = *env;
	/* The constants of macOS have the layout of x86_64, with mxcsr in the upper half. */
	if (new.flags >> 32) new = (struct __xpatch_fenv){ 0, new.flags >> 32 & NATIVE_FLUSH ? XP_FLUSH : 0 };
	feclearexcept(NATIVE_FLAGS);
	__xpatch_fesetround(new.control & (XP_ROUND_UP | XP_ROUND_DOWN));
	__builtin_ia32_ldmxcsr((__builtin_ia32_stmxcsr() & ~NATIVE_FLUSH) | xp_native_flags(new.flags)
	                       | (new.control & XP_FLUSH ? NATIVE_FLUSH : 0));
	return 0;
}

FENV int __xpatch_feholdexcept(struct __xpatch_fenv *env)
{
	__xpatch_fegetenv(env);
	return feclearexcept(NATIVE_FLAGS);
}

FENV int __xpatch_feupdateenv(const struct __xpatch_fenv *env)
{
	int flags = fetestexcept(NATIVE_FLAGS);
	__xpatch_fesetenv(env);
	return feraiseexcept(flags);
}
