//! Contract tests of the filesystem port against a real directory.

use std::os::unix::fs::symlink;

use fogon_core::qa::application::{PathKind, QaFilesystem};
use fogon_qa_runner::StdFilesystem;

#[test]
fn kinds_do_not_follow_the_last_symlink() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let root = dir.path();
    std::fs::write(root.join("f"), "x").unwrap_or_default();
    std::fs::create_dir(root.join("d")).unwrap_or_default();
    symlink(root.join("f"), root.join("l")).unwrap_or_default();
    let fs = StdFilesystem;
    assert_eq!(fs.kind(&root.join("f")), PathKind::File);
    assert_eq!(fs.kind(&root.join("d")), PathKind::Dir);
    assert_eq!(fs.kind(&root.join("l")), PathKind::Symlink);
    assert_eq!(fs.kind(&root.join("nope")), PathKind::Missing);
}

#[test]
fn a_scenario_is_read_only_when_it_is_a_small_regular_file() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
    let root = dir.path();
    std::fs::write(root.join("ok.yaml"), "version: 1").unwrap_or_default();
    std::fs::write(root.join("big.yaml"), vec![b'x'; 2049]).unwrap_or_default();
    std::fs::write(root.join("bin.yaml"), [0xff, 0xfe]).unwrap_or_default();
    symlink(root.join("ok.yaml"), root.join("link.yaml")).unwrap_or_default();
    let fs = StdFilesystem;
    assert_eq!(
        fs.read_scenario(&root.join("ok.yaml"), 2048),
        Ok("version: 1".to_owned())
    );
    assert!(fs.read_scenario(&root.join("big.yaml"), 2048).is_err());
    assert!(fs.read_scenario(&root.join("bin.yaml"), 2048).is_err());
    assert!(fs.read_scenario(&root.join("link.yaml"), 2048).is_err());
    assert!(fs.read_scenario(&root.join("dir"), 2048).is_err());
}
