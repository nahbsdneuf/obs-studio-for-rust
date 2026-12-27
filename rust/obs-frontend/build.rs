//! Embeds the Windows icon and version info into `obs.exe`.

fn main() {
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("installer")
        .join("assets")
        .join("obs.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    #[cfg(target_os = "windows")]
    {
        if !icon.is_file() {
            panic!("icon file is missing: {}", icon.display());
        }
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon.to_str().expect("icon path is not UTF-8"));
        res.set("ProductName", "OBS Studio (Rust remake)");
        res.set("FileDescription", "OBS Studio (Rust remake)");
        res.set("LegalCopyright", "GPL-2.0-or-later");
        if let Err(err) = res.compile() {
            panic!("cannot embed the Windows icon: {err}");
        }
    }
}
