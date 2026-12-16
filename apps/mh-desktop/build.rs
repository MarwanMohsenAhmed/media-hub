//! Embed the MediaHub icon into the Windows executable.
//! winresource auto-discovers rc.exe from the Windows SDK, so
//! this works from any terminal, not only Developer PowerShell.
//! A no-op everywhere else; Linux builds stay unaffected.
fn main() {
    println!("cargo:rerun-if-changed=assets/mediahub.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/mediahub.ico");
        resource.set("ProductName", "MediaHub");
        resource.set("FileDescription", "MediaHub - Watch, Download, Keep");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=icon embedding failed: {error}");
        }
    }
}
