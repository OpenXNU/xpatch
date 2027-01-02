# Writing patches

A patch is a C or Rust file that replaces a single function. Put your patches in one directory and pass it to `xpatch build`. The directory can contain patches for more than one library, only the ones for the library you are building are used.

## The PATCH line

Every patch needs a line like this:

```c
PATCH("libclosed.dylib", "gpu_supported", "10635b28e36a591c");
```

`xpatch new-patch` creates a file with it, which only calls the original function:

```shell
xpatch new-patch libclosed.dylib gpu_supported patches
```

The first two arguments of `PATCH` are the file name of the library and the name of the function. The third one is the hash printed by `xpatch list`. You can add more hashes if the patch works with several versions of the library.

You don't need to install `xpatch.h`, xpatch adds it to the include path when it compiles the patch.

## Calling the original function

The original function is still available with the prefix `original_`:

```c
int original_gpu_supported(unsigned vendor);
```

You can also call any other function that the library exports.

## Updating a patch

When a new version of the library changes the function, you will get an error:

```
error: gpu_supported changed: found 93c1b5e07a2d4f18; review the patch
```

`xpatch check-patches` lists all patches with this problem:

```shell
xpatch check-patches patches libclosed.dylib
```

Check that your patches are still correct for the new version, then run it again with `--accept` to add the new hashes to the `PATCH` lines. You don't have to name the libraries of macOS if you use `--cache`.

## Functions without a name

Functions that are not exported are shown as `-` by `xpatch list`. To patch one of them, choose a name yourself and use it both in the `PATCH` line and in your code. The function is found by its hash, which you can also give to `xpatch new-patch` together with `--name`. This does not work if the library contains two identical functions.

## Rust patches

```rust
#![no_std]

use xpatch::patch;

patch!("libclosed.dylib", "vendor_rank", "29cf78aa833a73f0");

#[unsafe(no_mangle)]
extern "C" fn vendor_rank(vendor: u32) -> i32 {
    match vendor {
        0x106b => 90,
        0x8086 => 60,
        _ => 0,
    }
}
```

You need to install the target first with `rustup target add x86_64-apple-darwin`. Patches can't panic because there is no panic handler, so you will get a linker error if you index a slice without checking its length, for example.

## Signatures

Functions that are called between native and translated code must be declared in `signatures.h` inside the patch directory (or passed with `--header`). These are the functions of macOS that the file uses, and the exported functions that native code calls. Files that are both translated do not need declarations to call each other.

You can leave out the documented functions of macOS. xpatch comes with declarations for the C library and other libraries in `/usr/lib`, see `crates/patch/api/system`. This command adds about 6000 functions and the methods of the frameworks:

```shell
xpatch fetch-declarations
```

It downloads the source of the [objc2](https://github.com/madsmtm/objc2) framework crates (7 MB) from crates.io, reads the types from it and stores them in `~/.local/share/xpatch`, or in the directory from `XPATCH_DATA`. You only have to run it once.

A declaration in `signatures.h` is used instead if there is one. If something is missing, xpatch stops and prints the names of all functions that you have to declare.

With `--call-undeclared`, xpatch prints the names and continues. The functions are called as if they only take and return integers, pointers and floating-point numbers, which is true for most of them. You then only have to declare the ones in the list that are variadic, or take or return a struct.


```c
typedef struct { long a, b; } pair;
typedef float v4 __attribute__((vector_size(16)));

pair two(long x);
v4 vec(v4 a, v4 b);
double library_scale(double x);
```

C patches do not need an entry there because xpatch reads their declaration from the C file. Functions patched in Rust do, so add the C prototype of the function to `signatures.h`:

```c
int vendor_rank(unsigned vendor);
```

Make sure that it matches the Rust function. xpatch can't check this.

Functions that never return have to be declared with `_Noreturn`, because there is no code after a call to them.

### Variadic functions

If the library calls a variadic function that xpatch does not know, declare the variant with a `va_list` too:

```c
#include <stdarg.h>

int report(const char *format, ...);
int vreport(const char *format, va_list args);
```

The name of the variant is the name of the function with a `v` before or after it, or with `AndArguments` at the end. `open`, `openat`, `fcntl`, `ioctl`, `semctl`, `sem_open` and `shm_open` do not need one.

If there is no variant, or if the library exports a variadic function, xpatch has to know the types of the optional arguments. This is also needed for exported functions that take a `va_list`. There are three ways to declare the types:

```c
#include "xpatch.h"

/* Described by a format string. */
void log_message(int level, const char *format, ...) __attribute__((format(printf, 2, 3)));
/* Pointers, with NULL at the end. */
void add_items(void *list, ...) __attribute__((sentinel));
/* Up to eight integers or pointers. */
int control(int fd, ...) INTEGER_ARGS;
```

Functions with `printf` or `scanf` in their name do not need the attribute. The attribute is also needed for imported functions such as `syslog` if the library uses `%Lf` with them. `%Lf` can't be passed to an exported function that works like `scanf`, the program stops in this case.

### Pointers to long double

`long double` has 8 bytes on arm64 macOS and 16 on x86_64, so the values behind a pointer have to be converted. xpatch needs to know how many there are. Use `ARRAY` with a number or the name of another parameter:

```c
#include "xpatch.h"

long double split(long double x, long double *whole ARRAY(1));
void scale(long double *values ARRAY(count), size_t count);
```

This also works for pointers to structs that contain a `long double`. The values are copied before and after the call, so the function must not keep the pointer.

### Functions without a name

A library can pass pointers to functions that it does not export, for example to register a callback. xpatch does not know the types of their arguments and guesses them. If the guess is probably wrong, it prints a warning with the hash of the function:

```
warning: these functions are used through pointers. Declare them in signatures.h if code outside of the library calls them:
  0xf08 function_8f730a7a8df5efeb (returns a struct)
```

Use this name to declare the function:

```c
three function_8f730a7a8df5efeb(three x);
```

You do not have to declare functions that are only passed to a declared function with the right parameter type, such as `qsort`. With `--verbose`, xpatch prints all functions of this kind.

### C++

The functions that clang calls for exceptions, `new` and `delete` are already declared. Other C++ functions are declared with their mangled names. If a constructor or destructor is called between native and translated code, add `RETURNS_THIS` to its declaration, because it returns `this` on arm64 only:

```c
void *_ZN5ShapeC1Ei(void *self, int size) RETURNS_THIS;
```

`std::string` has another layout on arm64, so translated code cannot use the libc++ of macOS. Build the libc++ of LLVM for arm64 and translate it once. Then pass it to all builds:

```shell
$ xpatch build --cpu any arm64/libc++.1.dylib libcxx-patches libc++.dylib
$ xpatch build --libcxx libc++.dylib Example.app patches Translated.app
```

xpatch copies the library to `Contents/Frameworks`, or next to the new file if it is not an app. `libcxx-patches/signatures.h` has to declare `swprintf` and `vswprintf`. Exceptions, `new` and `delete` must come from the libc++abi of macOS, so do not link a libc++abi into the library. Tested with LLVM 21.

### Objective-C

xpatch reads the types of all methods and protocols in the library, and in the libraries it is linked with if they come with the program. If your library is `Viewer.app/Contents/Frameworks/Shapes.framework/Shapes`, for example, it also reads `Viewer.app/Contents/Frameworks/Drawing.framework/Drawing`. Use `--types-from` for other libraries that contain arm64 code:

```shell
$ xpatch build --types-from libplugins.dylib libclosed.dylib patches out.dylib
```

Methods that are not in any of these libraries work without a declaration if their arguments and results are integers, pointers or floating-point numbers. xpatch also knows methods with a format string, such as `stringWithFormat:`, and after `xpatch fetch-declarations` the public methods of the frameworks with other types, such as `frame` and `convertRect:toView:`. If another one takes or returns a struct, or if the method is variadic, declare a function with its types and use `MESSAGE` to give the selector:

```c
#include "xpatch.h"

struct rect { double x, y, width, height; };

struct rect view_area(void *self, void *selector) MESSAGE("usableArea");
long add_all(void *self, void *selector, int count, ...) MESSAGE("addAll:") INTEGER_ARGS;
```

The name of the function does not matter. With `--verbose`, xpatch prints the selectors whose types it does not know. It warns about methods that seem to be variadic and are not declared. If classes use the same selector for different types, the class of the object decides at run time.

## What is not supported

Patches can use any C type for arguments and return values, except for structs that contain a `long double` together with a union, a bit-field or an unnamed field. Pointers to a `va_list` are not supported either. xpatch stops and prints the name of the function in these cases.

You can pass function pointers to a patch or return them. If the type of the pointer is not known, there are [some limits](design.md#function-pointers).

## Build options

* `--cache <file>`: read libraries of macOS from an arm64e shared cache. The other files of the cache have to be next to it. This also works with `list`, `scan` and `ir`.
* `--cpu <name>`: use the instructions of a specific CPU, for example `haswell`. By default, xpatch uses the CPU of your machine, and the library may crash on an older one. Use `any` for a library that runs on every CPU that macOS for x86_64 supports.
* `--header <file>`: read export and import prototypes from a specific C header instead of `signatures.h`.
* `--types-from <library>`: read the types of [Objective-C methods](#objective-c) from another library. Can be repeated.
* `--call-undeclared`: call functions of macOS that are not [declared](#signatures) instead of stopping.
* `--native-library <library>`: a library of the shared cache that is not translated, by its path in macOS. Can be repeated. Use this to translate macOS itself: all other libraries of the cache are then expected to be translated too, and are called directly.
* `--libcxx <library>`: use a [translated libc++](#c) for C++ code.
* `--no-lto`: disable link-time optimization.
* `--opt-level <0|1|2>`: lower levels build much faster, but the library is slower. Use them while you try out patches. They also disable link-time optimization. The default is 2.
* `--linker <path>`: link with Apple's `ld` instead of lld. Libraries need this to go into a shared cache, and it only works on a Mac.
* `--jobs <n>`: the number of threads. By default, xpatch uses one for each core. The library does not depend on it.
* `--verbose`: list all undeclared functions that are used through pointers.

If you want to look at the generated LLVM IR, use `xpatch ir <library> <patches> <output.ll>` (add `--glue <out.c>` to also write the ABI glue).
