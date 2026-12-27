fn main() {
    println!("cargo:rerun-if-changed=data/app.res");
    // значок, сведения о версии и манифест; собирается командой: zig rc /fo data/app.res data/app.rc (или rc.exe)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg-bin=PriceCheck={}/data/app.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    }
}
