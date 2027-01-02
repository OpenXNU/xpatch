# Design

## Overview

The code is split into these crates:

* `macho` parses the library and finds the functions in it
* `arm64` has the types for registers, conditions and immediates
* `isa` decodes the instructions and translates them to LLVM IR
* `ir` writes the LLVM IR
* `abi` finds out which registers and how much stack each function uses
* `lift` translates whole functions and generates the wrappers
* `patch` reads the patches and signatures, and generates the C code that connects them to the translated code
* `xpatch` is the command line tool, it also runs clang and the linker

xpatch writes the LLVM IR as text and does not link against LLVM.

## Registers and flags

Each arm64 register used by a function becomes a local variable (`alloca`), and LLVM's optimizer turns those into real registers.

The N, Z, C and V flags are also stored in variables. There is one more for the result of a signed "less than" comparison. It could be computed from N and V, but LLVM is not able to optimize that into a normal compare.

## Memory and ordering

In a compiled arm64 binary, relaxed atomic loads and stores look the same as ordinary `ldr` and `str`. Memory accesses are therefore emitted as `volatile`. Otherwise LLVM could move the read out of a loop that waits for another thread. The exception are accesses to the stack frame through `sp` or `x29`, if the function doesn't use the address of the frame for anything else.

Addresses are computed with integers, because arm64 code can get from one object to another by adding the distance between them, which LLVM does not allow for pointers. A `getelementptr` is only used for a scaled index like in `[x8, x9, lsl #2]`, which counts elements of an array, and for an index into the stack frame if a mask such as `and x9, x9, #15` proves that it can't leave the frame. x86_64 can then add the index in the load itself.

Memory ordering maps to x86_64 like this:

* `ldr` and `str` become `load volatile` and `store volatile` (x86 preserves load-load, store-store and load-store order)
* `ldar` and `ldapr` become `load atomic volatile acquire`
* `stlr` becomes `store atomic volatile seq_cst`, because arm64 does not allow `stlr` followed by `ldar` to reorder while x86 `mov` does
* `ldadd` and `swp` become `atomicrmw volatile seq_cst`
* `dmb ish` and `dsb ish` become `fence seq_cst`

## Floating-point NaN

Non-arithmetic operations (`fmov`, loads, stores, integer SIMD, `fcmp` and `fcvtzs`) match arm64 bit for bit. Arithmetic operations (`fadd`, `fsub`, `fmul`, `fdiv`) use native x86 instructions. Finite results, `-0.0` and infinities are bit-exact; when an arithmetic op produces a NaN, arm64 produces a positive quiet NaN and x86 produces a negative one, so only quiet-NaN status is guaranteed there.

LLVM moves floating-point operations as if the rounding mode never changed and nobody read the exception flags. Functions that use `fpcr`, `fpsr` or `<fenv.h>`, and the functions that call them directly, use the [constrained intrinsics](https://llvm.org/docs/LangRef.html#constrained-floating-point-intrinsics) of LLVM instead, which are slower. All other functions are not affected. Both registers are mapped to `mxcsr`. The constants and structs of `<fenv.h>` are different on arm64, so `crates/patch/src/fenv.c` contains replacements for its functions.

## System registers

* `cntvct_el0` and Apple's `S3_4_C15_C10_6` are `mach_absolute_time` converted to the 24 MHz of `cntfrq_el0`
* `tpidrro_el0` is the address of the thread-specific data, which has the same slots on both architectures
* `tpidr_el0` and `dit` only keep the value that was written to them

## Function calls and stack

A translated function only takes the registers it needs as arguments and returns the ones its callers read. Exported functions also have a second entry point that takes the registers in a struct. It is used for calls from native code.

Calls between translated and native code need the C declaration of the function, either from the patch or from `signatures.h`. xpatch does not parse C itself. It gets the types from the AST that clang writes as JSON, and compiles the declarations for arm64 to see how the arguments are passed there. It then generates a small C function that moves the arguments from the arm64 registers and stack to a normal C call, and the other way around. clang takes care of the x86_64 side.

The `PATCH` macro puts its arguments into a section of the object file. xpatch compiles every patch once to read them, and looks at the undefined symbols to see if the patch calls the original function.

Arguments of type `long double` are converted, because it is the same as `double` on arm64 macOS and has 80 bits on x86_64. For structs that contain one, xpatch generates a second struct with the arm64 layout and copies the fields one by one.

For a call to a variadic function, the generated C code builds a `va_list` that points to the arguments on the arm64 stack and calls the variant of the function that takes one, like `vprintf` for `printf`. This works without knowing the number of arguments, since arm64 macOS passes all variadic arguments on the stack. If there is no such variant, the types are read from the format string and the arguments are moved to the x86_64 registers. `open`, `fcntl` and a few others have no such variant. They get the next eight integers.

If the function takes a format string, `%Lf` is replaced with `%lf` before the call, because the argument is a `double`. For `NSString` and `CFStringRef`, xpatch creates a new string if the format contains `%Lf`.

An exported variadic function gets its arguments in x86_64 registers and has to write them to the arm64 stack. The generated code finds their types by reading the format string when the function is called.

A function that runs into the next one ends with a jump to it. If assembly code jumps into the middle of another function, it gets its own copy of that function.

The size of the stack frame is computed from the changes to `sp` and the accesses through `sp` and `x29`. The frame is allocated on the normal x86_64 stack. Arguments on the stack are read from the caller's frame.

If a function changes `sp` by an amount that is not known at build time, its `sp` is the real stack pointer, and every write to it becomes `llvm.stackrestore`. These functions are not inlined.

With `-Oz`, clang moves instructions that occur several times into new functions, which use the registers and the stack frame of their caller. xpatch copies their code back into the callers before it translates them. The build fails if such code has its own stack frame and calls a function that can throw into the caller.

## Programs and linked files

The new file is a program, library or plugin like the original one, and keeps its install name, search paths, SDK version, stack size and `Info.plist`. It is linked with the same libraries in the same order. xpatch writes a `.tbd` file for each of them with the symbols that the original file takes from it, so the libraries do not have to be there at build time. Symbols that can be missing stay optional.

dyld fills in addresses from chained fixups, or from the opcodes in `LC_DYLD_INFO` if the file was built for macOS 11 or older. xpatch reads both and lets the linker write new ones.

Two translated files do not need the types of each other's functions. Each exported function `name` also gets the symbol `xpatch$name`, which takes the arm64 registers in a struct. Calls to an undeclared function in a file outside of `/usr/lib` and `/System` use this symbol, so all files that belong together have to be translated. The normal symbol is for native code and needs the declaration.

With `--libcxx`, a translated file takes the symbols of libc++ from a translated copy. What the copy does not have, like the functions for exceptions, still comes from macOS.

## Function pointers

Every function whose address is used in the library gets a small entry in a table written in assembly, and its address is replaced with the address of that entry. Native code can call the entry like any other function.

`blr` and `br` call a routine that looks at the target. If it is in the table, the translated function is called directly, with the arguments in registers. If it is in the table of another translated file, which is recognised by a mark after each entry, the function gets the registers in a struct. Otherwise it is a native function, and up to 8 integer and 8 floating-point arguments and the arguments on the stack are passed on. Pointers into the original arm64 code trap.

If xpatch has the C declaration of the function, the entry uses it. Functions that are not exported can be [declared by their hash](patching.md#functions-without-a-name).

Many pointers are passed to a declared function or returned by one, like the comparison function of `qsort`. If their type needs a conversion, the generated code remembers it when it sees the pointer, and uses it for all later calls.

If the type is still not known, a call between native and translated code does not work if the function

* takes or returns a struct by value,
* is variadic or uses `long double`, or
* has more than 8 arguments on the stack, or ones that are smaller than 8 bytes.

This can happen with pointers that are stored in a struct or passed as `void *`.

## Chains of selects

clang often turns a `switch` with small cases into a list of `cmp` and `csel` instructions, which is fast on Apple's CPUs. x86_64 needs more time for them than for a jump, and clang would not do this there. If a register is compared with at least 4 constants, and at least twice as many `csel` depend on it, `lift` emits a `switch` with a copy of the code for each constant. LLVM then removes the selects in the copies.

## Jump tables

A `br` that jumps inside the function comes from a `switch`. xpatch follows the constants in the function to find the table that the address was loaded from, reads the targets from it and emits an LLVM `switch`. The table ends after the number of entries that the function checks for with `cmp` and `b.hi` or `b.ls`, or at the next address that the library uses. If the table can't be found, the `br` is treated as a call through a pointer.

## Data

The segments of the library are copied into the new one. Pointers in them are replaced with references to the new functions and data. Static constructors run when the new library is loaded.

## Thread-local variables

On arm64, the address of a thread-local variable is returned by a function in its descriptor. xpatch finds these calls and uses a normal `thread_local` variable of LLVM instead, so the linker creates new descriptors for x86_64. Variables from other libraries work the same way.

## Exceptions

The `try` blocks and destructors of a function are listed in `__unwind_info` and `__gcc_except_tab`. Calls inside of them become `invoke` instructions in LLVM IR, which continue in a landing pad if the function throws. The landing pad moves the exception to `x0` and the number of the matching type to `x1`, and jumps to the arm64 handler. LLVM writes new tables for x86_64, so exceptions can pass through native and translated functions in any order.

If a C++ type is defined in a header, each file that uses it has its own copy of the type information. On arm64 the names of such types are compared. The C++ runtime of x86_64 only compares addresses, so xpatch gives these types a weak symbol and dyld picks one of them for all files.

Each function keeps its own personality function, so a library can contain C++ code, C code with `__attribute__((cleanup))` and Objective-C code with `@try` and `@synchronized`. The tests throw different kinds of exceptions through all of them, including foreign exceptions and `pthread_exit`. They run on Linux and use a small replacement of the Objective-C runtime there. The same code was also tested on macOS 26 with its own unwinder and runtime.

## Functions of macOS

The declarations in `crates/patch/api/system` only contain what matters for a call, so a `FILE *` is a `void *`. They were written for xpatch from public documentation. The ones for frameworks are not part of xpatch. `xpatch fetch-declarations` creates them on the computer of the user from the Rust bindings of [objc2](https://github.com/madsmtm/objc2), see `crates/declarations`. xpatch adds the ones that the library needs to the header of the user. They are not used for functions that the library imports from a library outside of `/usr/lib` and `/System`.

On x86_64, some old functions still use a `struct stat` or `struct dirent` with 32-bit inode numbers. The current variant of `stat` is called `stat$INODE64` there, so xpatch changes these names.

## Objective-C

The runtime finds classes, categories and selectors by the names of their sections. The linker could move these sections, but the translated code relies on the distances between them. So each data segment is linked as a single section. After linking, xpatch replaces its header with the original ones and computes the signature again.

Method lists contain 32-bit offsets to the functions. They are replaced with offsets to the entries described in [Function pointers](#function-pointers), so the runtime calls translated methods like any others.

`objc_msgSend` passes on the arguments of the method, so a call needs the types of the method and not those of `objc_msgSend`. xpatch looks for the selector in `x1` and takes the types from the methods and protocols in the library and the other libraries of the program, or from a declaration with `MESSAGE`. The types of a method do not tell that it is variadic, so methods of other libraries that read arguments from the stack without a need for it are left out. The generated C code then calls `objc_msgSend` with these types, or `objc_msgSend_stret` if x86_64 returns the result in memory. If the selector is only known at run time, it is looked up in a table of the methods that need a conversion. The same table is used if several classes have methods with this selector and different types, like `duration`, which is a `double` in `NSAnimation` and a `CMTime` in `AVAsset`. `sends.c` then asks the runtime for the types of the method that the object has. All others are called like an unknown function pointer.

Methods with a format string are called through their variants with a `va_list`, for example `initWithFormat:arguments:`. This does not work for messages to `super`, the program stops there.

The tests in `crates/xpatch/tests/objc` check that the sections are correct. Only macOS can run the translated classes.

## System calls

`svc #0x80` becomes `syscall`. BSD system calls have the same numbers on both architectures, and Mach traps only differ in the sign. The kernel returns errors in the carry flag on both. The structs that a call reads or writes are not converted. Calls that depend on the CPU, with the number `0x80000000`, crash the program.

## Swift

Swift passes `self` in `x20`, errors in `x21` and up to four results in `x0` to `x3`. On x86_64 it uses `r13`, `r12`, and `rax`, `rdx`, `rcx` and `r8`. The order is the same on both, also for structs, so Swift functions can be called without knowing their types. xpatch treats all symbols that start with `$s` or `swift_` this way, and they do not need a declaration unless they are patched.

The metadata of Swift contains 32-bit distances to functions and to other data. xpatch follows the descriptors of types, protocols and conformances, the mangled names and the key paths to find them, and writes them again for the new addresses. The layouts are described in [Metadata.h](https://github.com/swiftlang/swift/blob/main/include/swift/ABI/Metadata.h) of Swift.

Small arguments on the stack are packed on arm64 and take 8 bytes each on x86_64. The size of each one is taken from the instructions that load or store it. For calls between the library and other code, the layout is passed along and `runtime.c` converts it.

`async` functions continue in the next function with a jump, which has to stay a jump to not fill the stack. They are translated to LLVM functions with the `swifttailcc` calling convention, and use registers instead of the `cpu` struct for their arguments. The callee removes the arguments from the stack, so both sides have to agree on their number. xpatch finds the functions in the `__swift_as_entry`, `__swift_as_ret` and `__swift_as_cont` sections and in the records of async function pointers. If a function does not use its last arguments, their number is taken from its mangled name. Closures and the functions in witness tables are not exported, so their names are only known if the library is not stripped. The sizes of structs and enums in the name come from the metadata of the library, and the code of the getters shows whether a struct is passed in registers or as a pointer. If a size is still unknown, the calls in the library are used, and xpatch prints a warning if there could be more arguments.

Calls to Swift functions in other libraries do not use the `cpu` struct if the mangled name tells how many arguments the function has, and all of them fit into registers. xpatch passes the registers on in the same order, so it does not need the types. The name also tells which registers contain results. Other functions are called like function pointers, which is slower.

arm64 has variants of `swift_retain`, `swift_release`, `objc_retain` and `objc_release` for each register, like `swift_retain_x19`. They are replaced with calls to the normal functions.

Enums with several payloads use the unused bits of pointers for the tag, and these are different on both architectures. The values can be anywhere in memory, so xpatch cannot convert them. Translated libraries can use such values together because their code and metadata use the same bits, and the Swift runtime only accesses them with functions from the metadata. The standard library does not have to be translated. Its only public enums of this kind are in the iterators of `Dictionary` and `Set`, and both architectures use the same bit there.

`xpatch check-native` takes the libraries that are translated and the programs and libraries that are not:

```shell
$ xpatch check-native libshapes.dylib libdrawing.dylib --native Viewer
```

It lists each native file that imports a Swift symbol of a library with such an enum, or of a library that uses one. The symbols do not tell which types are used inside of others, so not every file in the list has a problem. It also lists translated libraries that use such an enum from a native library.

## Building large libraries

Libraries with more than 16,000 instructions are split into parts of about 8,000, which are compiled at the same time. ThinLTO then copies small functions between the parts and clang optimizes each part on its own. The number of parts only depends on the library, so every machine builds the same file.

All data is in the first part. Objective-C and Swift metadata contains relative pointers, and the Mach-O format for x86_64 can only store the distance between two symbols if both are in the same object. Functions that such a pointer refers to are in the first part too.

## arm64e

Universal files can contain an arm64 and an arm64e version of the library. xpatch uses arm64 if both exist, because the code does the same with fewer instructions. The programs of macOS 27 have a second arm64e version for newer processors, which is only used if it is the only one.

Pointers are not signed on x86_64. Instructions that sign or check a pointer are removed, together with the comparison that compilers add after them to crash on a wrong signature.

## Libraries from the shared cache

Apple builds all libraries of macOS into one large file, the shared cache of dyld. The linker of the cache removes parts of each library, which xpatch puts back:

* Stubs and pointers to other libraries are shared by all of them. xpatch copies the ones that the code uses, and finds the names of their targets in the symbol tables.
* Code contains the addresses of selectors, instead of loading them from `__objc_selrefs`. It loads them again after the translation, because the runtime has to be able to change them.
* Several segments can be in the same page. Code computes the address of a page only once, so xpatch joins them.
* Method lists are sorted, combined with the lists of categories and refer to a common table of strings. xpatch restores the original lists, so that the runtime prepares them like those of any other library.

Functions of libraries that are only loaded when they are needed are looked up with `dlsym` at the first call.

## Adding an instruction

Instructions are grouped into directories in `crates/isa/src`. For example, `udiv` is in `mul_div`. To add a new one:

1. Add it to the enum in `mod.rs`.
2. Add its encoding to `decode.rs`, written like the diagrams in the Arm manual.
3. Generate the LLVM IR in `lift.rs`. The registers it uses are recorded automatically.
4. Add an encoding of it (and its variable register or immediate fields) to `cases.rs`.

The tests instantiate every row in `cases.rs` with equal registers, register 31 and random values, then run them in QEMU and in the translated code and compare registers, memory and flags. Coverage is counted automatically by running the decoder over the Arm AARCHMRS form list in `crates/isa/data/a64_forms.tsv`.
