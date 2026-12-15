//! Sets the dynamic library name from the ABI major version
//! (Linux: `SONAME libfsip.so.1`, macOS: `install_name @rpath/libfsip.1.dylib`),
//! so an incompatible ABI is never loaded silently.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match os.as_str() {
        "linux" | "freebsd" | "netbsd" | "openbsd" | "android" => {
            println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,libfsip.so.1");
        }
        "macos" | "ios" => {
            println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libfsip.1.dylib");
        }
        _ => {}
    }
    println!("cargo:rerun-if-changed=build.rs");
}
