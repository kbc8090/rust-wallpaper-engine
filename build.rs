fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MPV_DLL_NAME");

    // libmpv is "delay-loaded": Windows loads the DLL when the program first uses
    // it rather than before it starts. So if libmpv-2.dll is missing, the program
    // can say so itself (see win::libmpv_loads) instead of Windows refusing to
    // start the .exe with a system error. (This needs an MSVC-style mpv.lib; the
    // build workflow makes one from the DLL and sets MPV_DLL_NAME to its name.)
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let dll = std::env::var("MPV_DLL_NAME").unwrap_or_else(|_| "libmpv-2.dll".to_owned());
        println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-env=MPV_DLL_NAME={dll}");
    }

    // Embed the icon in the .exe (resource id 1: the tray icon loads it from
    // there too). If the resource compiler isn't available, build without it.
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("assets/icon.ico", "1");
        res.set("FileDescription", "Rusty Wallpaper Engine");
        res.set("ProductName", "Rusty Wallpaper Engine");
        res.set("InternalName", "RustWallpaper");
        res.set("OriginalFilename", "RustWallpaper.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the app icon: {e}");
        }
    }
}
