fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut resource = winres::WindowsResource::new();
        resource.set_icon("assets/lumen.ico");
        resource.set("ProductName", "Lumen File Explorer");
        resource.set("FileDescription", "Lumen File Explorer");
        resource.set("OriginalFilename", "lumen-file-explorer.exe");
        resource.compile().expect("failed to embed Lumen folder icon");
    }
}
