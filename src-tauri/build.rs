fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=icons/tray-icon.png");
    for s in [16, 20, 24, 28, 32] {
        println!("cargo:rerun-if-changed=icons/tray-{s}.png");
    }
    tauri_build::build()
}
