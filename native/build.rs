#[path = "src/ui/assets/file_icon/artwork.rs"]
mod file_artwork;
mod resources;
fn main() {
    println!("cargo:rerun-if-changed=windows.manifest");
    println!("cargo:rerun-if-changed=artwork");
    println!("cargo:rerun-if-changed=resources.rs");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    resources::render(&out);
    println!("cargo:rerun-if-changed=src/ui/assets/file_icon");
    file_artwork::render(&out);
    winresource::WindowsResource::new()
        .set_icon(out.join("qing-zip.ico").to_str().unwrap())
        .set("FileDescription", "qing-zip")
        .set("ProductName", "qing-zip")
        .set("OriginalFilename", "qing-zip.exe")
        .set_manifest_file("windows.manifest")
        .compile()
        .expect("compile application icon, version and PerMonitorV2 manifest");
}
