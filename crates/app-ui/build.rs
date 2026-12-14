fn main() {
    println!("cargo:rerun-if-changed=assets/mediahub.ico");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/mediahub.ico");
        res.set("ProductName", "MediaHub");
        res.set("FileDescription", "MediaHub Desktop");
        res.set("CompanyName", "MediaHub");
        if let Err(err) = res.compile() {
            panic!("failed to compile Windows icon resource: {err}");
        }
    }
}
