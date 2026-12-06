//! The emulator is a dev and test tool: it can never be published (AC 25).

use std::path::Path;

#[test]
fn the_crate_is_never_published() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let own = std::fs::read_to_string(root.join("Cargo.toml")).expect("the manifest");
    let workspace =
        std::fs::read_to_string(root.join("../../Cargo.toml")).expect("the workspace manifest");
    let direct = own.lines().any(|line| line.trim() == "publish = false");
    let inherited = own
        .lines()
        .any(|line| line.trim() == "publish.workspace = true")
        && workspace
            .lines()
            .any(|line| line.trim() == "publish = false");
    assert!(
        direct || inherited,
        "the emulator must have publish = false"
    );
}
