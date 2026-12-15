//! Embed the MediaHub icon into the Windows executable.
//! Uses the Windows resource compiler when available; a no-op
//! everywhere else so Linux builds stay unaffected.
fn main() {
    println!("cargo:rerun-if-changed=assets/mediahub.ico");
    #[cfg(windows)]
    {
        let rc = "1 ICON \"assets/mediahub.ico\"\n";
        let dir = std::env::var("OUT_DIR").unwrap_or_default();
        let rc_path = std::path::Path::new(&dir).join("mediahub.rc");
        let res_path = std::path::Path::new(&dir).join("mediahub.res");
        if std::fs::write(&rc_path, rc).is_ok()
            && std::process::Command::new("rc.exe")
                .arg(format!("/fo{}", res_path.display()))
                .arg(&rc_path)
                .status()
                .is_ok_and(|status| status.success())
        {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
    }
}
