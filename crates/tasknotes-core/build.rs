//! Names the host the core is built for, so the code says which one it means
//! (ADR 0015, 0016): `durable_object` for an Account's database online, and
//! `browser` for the website's Device Copy (feature `browser`). Neither is
//! set for a native build, whose databases are files.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(durable_object)");
    println!("cargo::rustc-check-cfg=cfg(browser)");
    println!("cargo::rerun-if-changed=build.rs");
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
    let browser = std::env::var_os("CARGO_FEATURE_BROWSER").is_some();
    if wasm {
        println!(
            "cargo::rustc-cfg={}",
            if browser { "browser" } else { "durable_object" }
        );
    }
}
