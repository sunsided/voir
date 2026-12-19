//! Embeds voir's icon and version information into `voir.exe` on Windows.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/voir.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/voir.ico");
        resource
            .compile()
            .expect("embed the Windows icon and version information");
    }
}
