#![no_std]

/// xpatch compiles a patch once with `cfg(xpatch_info)` and reads the static from the object file.
#[macro_export]
macro_rules! patch {
    ($library:literal, $function:literal, $($hash:literal),+ $(,)?) => {
        #[cfg(xpatch_info)]
        #[used]
        #[unsafe(link_section = "__DATA,__xpatch")]
        static XPATCH_INFO: [u8; concat!($library, "\0", $function, $("\0", $hash),+).len()] =
            $crate::to_array(concat!($library, "\0", $function, $("\0", $hash),+));
    };
}

pub const fn to_array<const N: usize>(text: &str) -> [u8; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = text.as_bytes()[i];
        i += 1;
    }
    out
}
