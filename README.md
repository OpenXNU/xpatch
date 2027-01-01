<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/logo-dark.svg">
  <img src=".github/logo-light.svg" alt="OpenXNU" width="320">
</picture>

# xpatch

xpatch is a tool to statically recompile arm64 macOS programs and libraries for x86_64. It also lets you replace functions with your own versions, written in C or Rust. It can be used to run a program or library on Intel Macs when only an arm64 version of it exists.

This project is still in an early stage. The instruction set of the M1 to M4 is implemented except for a few cases listed under [known issues](#known-issues). Programs, libraries, plugins and whole apps written in C, C++, Objective-C and Swift work.

## How it works

The recompiler splits the file into functions and translates each of them to LLVM IR, one instruction at a time. The IR is then compiled with clang and linked into a new file together with your patches. Everything happens at build time, there is no JIT or interpreter.

If an instruction is not supported, xpatch prints its address and stops. With `--trap-unsupported` it continues, and the library crashes if it ever reaches the instruction. This is useful for code that is only used on newer Macs. `xpatch scan` counts the unsupported instructions in one or more libraries. More details can be found in [docs/design.md](docs/design.md).

## Building

You will need Rust 1.88 or later and LLVM 21 (`clang` and `ld64.lld`).

```shell
git clone https://github.com/OpenXNU/xpatch.git
cd xpatch
cargo build --release
```

The binary is placed in `target/release/xpatch`.

## Usage

First, list the functions in the library:

```shell
$ xpatch list libclosed.dylib
0x238 10635b28e36a591c gpu_supported
0x248 29cf78aa833a73f0 vendor_rank
```

The second column is a hash of the function. xpatch uses it to check that a patch is applied to the version of the function it was written for.

To replace `gpu_supported`, create a file called `patches/gpu_supported.c`:

```c
#include "xpatch.h"

PATCH("libclosed.dylib", "gpu_supported", "10635b28e36a591c");

int original_gpu_supported(unsigned vendor);

int gpu_supported(unsigned vendor)
{
	return vendor == 0x8086 || original_gpu_supported(vendor);
}
```

If native code calls other functions of the library, declare them in `patches/signatures.h`:

```c
int vendor_rank(unsigned vendor);
```

Then build the new library:

```shell
$ xpatch build libclosed.dylib patches out.dylib
libclosed.dylib: 1 translated, 1 replaced
```

Programs and plugins are translated in the same way. For an app, xpatch copies the bundle and translates every arm64 file in it. The patch directory can be empty. Download the declarations of the frameworks once before you translate the first app:

```shell
$ xpatch fetch-declarations
$ xpatch build Example.app patches Translated.app
```

Programs written in C++ also need a [translated libc++](docs/patching.md#c).

The libraries of macOS itself are only in its shared cache. Pass the arm64e cache with `--cache` and use the name of the library:

```shell
$ xpatch --cache dyld_shared_cache_arm64e build /usr/lib/libz.1.dylib patches libz.1.dylib
```

`build-libraries` translates many of them at once, which is much faster than separate builds:

```shell
$ xpatch --cache dyld_shared_cache_arm64e build-libraries patches out /usr/lib/libz.1.dylib /usr/lib/libbz2.1.0.dylib
```

This is new, and not all libraries can be built yet.

See [docs/patching.md](docs/patching.md) for Rust patches, signature files and the other options.

## Known issues

xpatch stops with an error if the library uses one of these:

* SME, AMX, and the saturation flag of `fpsr`
* Functions of macOS that are not [declared](docs/patching.md#signatures), unless you use `--call-undeclared`
* Encrypted code, like in iPhone and iPad apps from the App Store
* Exported variadic functions that are declared, unless the [types of the arguments are known](docs/patching.md#variadic-functions)
* Pointers to `long double` without a [number of elements](docs/patching.md#pointers-to-long-double), and structs that contain a `long double` together with a union or a bit-field

Native code can only call exported functions that are declared. xpatch prints a warning if the file exports others. Translated files can call each other without declarations.

The new file has another signature than the original one. Programs that check their own signature, or need entitlements, may not work.

Some calls through function pointers between the library and other code build, but do not work correctly. xpatch prints a warning for functions where this is likely, see [docs/design.md](docs/design.md#function-pointers).

`std::string` has another layout on arm64. Translated programs use a [translated libc++](docs/patching.md#c) for this reason, but cannot exchange strings with native C++ libraries.

Swift stores enums with several payloads in a different way on x86_64. Translated libraries can exchange them with each other, but not with native code if the enum is `@frozen` or its library was built without library evolution. `xpatch check-native` finds native programs and libraries that could be affected.

Calls from native code to an `async` function of Swift crash if the function has 8 or more integer arguments and does not use the last ones, and xpatch cannot find their number. This is only possible for closures and protocol methods in stripped libraries, and for functions with a parameter of unknown size. xpatch prints a warning in both cases.

Variadic Objective-C methods have to be declared. Other methods only have to be declared if they take or return structs and xpatch cannot read them from the library or [other libraries of the program](docs/patching.md#objective-c). The public methods of the frameworks, like `frame`, are known after `xpatch fetch-declarations`.

## Running the tests

```shell
cargo test
```

The tests compare the translated code with QEMU, so `qemu-aarch64` and `llvm-mc` need to be installed. You can set `QEMU_AARCH64` if QEMU is not in your `PATH`.

## License

xpatch is licensed under the MIT license.
