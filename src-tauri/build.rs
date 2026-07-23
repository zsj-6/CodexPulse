fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["get_token_history"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("failed to run Tauri build script");
}
