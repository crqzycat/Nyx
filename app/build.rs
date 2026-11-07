fn main() {
    // The hidden menu mod (built from nyx-menu-mod) is embedded in the launcher.
    // Put the built jar at app/resources/nyxmenu.jar; without it an empty file is embedded and the mod is skipped.
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let src = std::path::Path::new("resources/nyxmenu.jar");
    let dst = std::path::Path::new(&out).join("nyxmenu.jar");
    println!("cargo:rerun-if-changed=resources/nyxmenu.jar");
    if src.exists() {
        std::fs::copy(src, &dst).expect("copy nyxmenu.jar");
    } else {
        std::fs::write(&dst, b"").expect("write placeholder");
    }
    tauri_build::build();
}
