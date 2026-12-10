//! Build script: registers the app's custom commands, so Tauri generates its `allow-fogond-connection` permission.

fn main() {
    // `tauri::generate_context!` needs `frontendDist` to exist. Checks that only compile the crate (clippy, the tests)
    // run without a front-end build, so make sure the directory is there; `pnpm --filter desktop build` fills it.
    std::fs::create_dir_all("../dist").expect("failed to create the frontend dist directory");
    let manifest = tauri_build::AppManifest::new().commands(&[
        "fogond_connection",
        "fogond_start",
        "pick_folder",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("failed to run the Tauri build script");
}
