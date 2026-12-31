fn main() {
    println!("cargo:rerun-if-changed=native/nana");
    println!("cargo:rustc-check-cfg=cfg(nana_selected_worker)");
    println!("cargo:rustc-check-cfg=cfg(qing_packaged)");
    if !matches!(std::env::var("TARGET").as_deref(), Ok("x86_64-pc-windows-msvc" | "aarch64-pc-windows-msvc")) {
        return;
    }
    println!("cargo:rustc-cfg=nana_selected_worker");
    if std::env::var_os("CARGO_FEATURE_SHARED_APP").is_some() {
        // The shared image also imports TaskDialogIndirect from comctl32 v6.
        println!("cargo:rustc-link-arg-bin=qzip=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=qzip=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }
    let mut native = cc::Build::new();
    // Rust application size tuning must not reduce native decoder throughput.
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        native.opt_level(3);
    }
    native.cpp(true)
        .include("native/nana/vendor/SevenZip/CPP")
        .files([
            "native/nana/bridge.cpp",
            "native/nana/worker.cpp",
            "native/nana/process.cpp",
        ])
        .std("c++20")
        .flag("/EHsc")
        .flag("/guard:cf")
        .flag("/GS")
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("NOMINMAX", None)
        .define("WIN32_LEAN_AND_MEAN", None)
        .compile("qing_selected_worker");
    for library in ["ole32", "oleaut32", "advapi32", "uuid", "user32"] {
        println!("cargo:rustc-link-lib={library}");
    }
}
