fn main() {
    #[cfg(target_os = "windows")]
    {
        if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("resources/pearlink.ico");
            res.set("ProductName", "PearLink");
            res.set("FileDescription", "PearLink P2P File Transfer");
            res.set("CompanyName", "Ritolino");
            res.set("LegalCopyright", "Copyright (c) 2026 Ritolino (MIT OR Apache-2.0)");
            res.set("OriginalFilename", "pearlink.exe");
            res.set("InternalName", "pearlink");
            res.compile().expect("Failed to compile Windows PE resources");
        }
    }
    println!("cargo:rerun-if-changed=resources/pearlink.ico");
}
