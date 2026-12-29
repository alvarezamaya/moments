// SPDX-License-Identifier: Apache-2.0
fn main() {
    // Consumers linking an absolute path must be able to move the library.
    // Name the actual Cargo artifact, including when cross-compiling.
    println!("cargo::rerun-if-changed=build.rs");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux") => println!("cargo::rustc-link-arg-cdylib=-Wl,-soname,libmoments_ffi.so"),
        Ok("macos") => {
            println!("cargo::rustc-link-arg-cdylib=-Wl,-install_name,@rpath/libmoments_ffi.dylib")
        }
        _ => {}
    }
}
