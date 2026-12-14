fn main() {
    #[cfg(target_os = "windows")]
    {
        if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("resources/peralink.ico");
            res.set("ProductName", "Peralink");
            res.set("FileDescription", "Peralink P2P File Transfer");
            res.set("CompanyName", "Ritolino");
            res.set("LegalCopyright", "Copyright (c) 2026 Ritolino (MIT OR Apache-2.0)");
            res.set("OriginalFilename", "peralink.exe");
            res.set("InternalName", "peralink");
            res.compile().expect("Failed to compile Windows PE resources");
        }
    }
    println!("cargo:rerun-if-changed=resources/peralink.ico");
}
