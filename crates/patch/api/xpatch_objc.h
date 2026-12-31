#pragma once

/* What clang calls for Objective-C. Include this in signatures.h for libraries written in it. */

#include <stdbool.h>
#include <stddef.h>

void *objc_alloc(void *class);
void *objc_allocWithZone(void *class);
void *objc_alloc_init(void *class);
void *objc_opt_new(void *class);
void *objc_opt_self(void *object);
void *objc_opt_class(void *object);
bool objc_opt_isKindOfClass(void *object, void *class);
bool objc_opt_respondsToSelector(void *object, void *selector);

void *objc_retain(void *object);
void objc_release(void *object);
void *objc_autorelease(void *object);
void *objc_retainAutorelease(void *object);
void *objc_autoreleaseReturnValue(void *object);
void *objc_retainAutoreleaseReturnValue(void *object);
void *objc_retainAutoreleasedReturnValue(void *object);
void *objc_unsafeClaimAutoreleasedReturnValue(void *object);
void *objc_retainBlock(void *block);
void objc_storeStrong(void *variable, void *object);
void *objc_autoreleasePoolPush(void);
void objc_autoreleasePoolPop(void *pool);

void *objc_initWeak(void *variable, void *object);
void *objc_storeWeak(void *variable, void *object);
void *objc_loadWeak(void *variable);
void *objc_loadWeakRetained(void *variable);
void objc_destroyWeak(void *variable);
void objc_copyWeak(void *to, void *from);
void objc_moveWeak(void *to, void *from);

void *objc_getProperty(void *object, void *selector, ptrdiff_t offset, bool atomic);
void objc_setProperty(void *object, void *selector, ptrdiff_t offset, void *value, bool atomic, signed char copy);
void objc_setProperty_atomic(void *object, void *selector, void *value, ptrdiff_t offset);
void objc_setProperty_nonatomic(void *object, void *selector, void *value, ptrdiff_t offset);
void objc_setProperty_atomic_copy(void *object, void *selector, void *value, ptrdiff_t offset);
void objc_setProperty_nonatomic_copy(void *object, void *selector, void *value, ptrdiff_t offset);
void objc_copyStruct(void *to, const void *from, ptrdiff_t size, bool atomic, bool has_strong);
void objc_enumerationMutation(void *collection);

_Noreturn void objc_exception_throw(void *object);
_Noreturn void objc_exception_rethrow(void);
void *objc_begin_catch(void *exception);
void objc_end_catch(void);
_Noreturn void objc_terminate(void);
int objc_sync_enter(void *object);
int objc_sync_exit(void *object);
_Noreturn void _Unwind_Resume(void *exception);

void _Block_object_assign(void *to, const void *object, int flags);
void _Block_object_dispose(const void *object, int flags);
