fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/volna.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("packaging/windows/volna.ico")
        .set("ProductName", "Volna")
        .set("FileDescription", "Volna")
        .compile()
        .expect("Failed to embed the Windows icon");
}
