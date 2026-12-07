fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/print_macos.m");
        cc::Build::new()
            .file("src/print_macos.m")
            .flag("-fobjc-arc")
            .compile("newpdf_print_macos");
        println!("cargo:rustc-link-lib=framework=PDFKit");
        println!("cargo:rustc-link-lib=framework=AppKit");
    }
}
