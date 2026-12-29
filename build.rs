fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "TabDesk")
            .set(
                "FileDescription",
                "TabDesk - multi-tab remote desktop manager",
            )
            .set("CompanyName", "lujin3")
            .set("LegalCopyright", "Copyright (c) lujin3")
            .set("OriginalFilename", "tabdesk.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource compile failed: {e}");
        }
    }
}
