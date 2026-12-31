/* <fenv.h>, see src/fenv.c. Each declaration has a line of its own. */

int __xpatch_fegetround(void);
int __xpatch_fesetround(int mode);
int __xpatch_feclearexcept(int flags);
int __xpatch_feraiseexcept(int flags);
int __xpatch_fetestexcept(int flags);
int __xpatch_fegetexceptflag(unsigned short *out, int flags);
int __xpatch_fesetexceptflag(const unsigned short *in, int flags);
int __xpatch_fegetenv(struct __xpatch_fenv *env);
int __xpatch_fesetenv(const struct __xpatch_fenv *env);
int __xpatch_feholdexcept(struct __xpatch_fenv *env);
int __xpatch_feupdateenv(const struct __xpatch_fenv *env);
