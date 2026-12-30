fn main() {
    // Commands that are named here can only be called by windows with the permission.
    let commands = tauri_build::AppManifest::new().commands(&[
        "rpc",
        "listen",
        "save_export",
        "save_backup",
        "restore_backup",
    ]);
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    tauri_build::try_build(attributes).expect("the app's configuration is valid");
}
