fn main() {
    // build.rs runs on the host. Only link AppKit/CFNetwork for a Mac target.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/network_proxy/macos.m");
        cc::Build::new()
            .file("src/network_proxy/macos.m")
            .flag("-fobjc-arc")
            .compile("repowing_proxy");
        println!("cargo:rustc-link-lib=framework=CFNetwork");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
