//! A Windows build gets its icon and version details embedded in the exe. The icon is resource 1,
//! which GPUI gives the window and the tray icon loads.

fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_exe_details();
    }
}

/// Only when building on Windows itself, where the resource compiler is at hand.
#[cfg(windows)]
fn embed_exe_details() {
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/coolwave.ico");
    println!("cargo::rerun-if-changed={}", icon.display());
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon_with_id(icon.to_str().expect("icon path"), "1");
    resource.set("ProductName", "Coolwave");
    resource.set("FileDescription", "Coolwave");
    resource.set("OriginalFilename", "coolwave.exe");
    resource.set("LegalCopyright", "Copyright (c) 2026 xnixy. MIT license.");
    resource.compile().expect("embed the app icon");
}
