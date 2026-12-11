//! The skill installer on temporary directories: never touches a real home directory.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use fogon_claude_code::FsSkillInstaller;
use fogon_core::factory::application::{Skill, SkillInstaller, SkillPack, install_skills};
use fogon_yaml::EmbeddedSkillPack;

fn skill(name: &str, body: &str) -> Skill {
    Skill {
        name: name.to_owned(),
        description: "d".to_owned(),
        content: format!("---\nname: {name}\ndescription: d\n---\n{body}\n"),
    }
}

fn names(config: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(config.join("skills"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with('.'))
        .collect();
    found.sort();
    found
}

#[test]
fn it_writes_each_skill_where_claude_code_reads_it() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("claude");
    let skills = EmbeddedSkillPack.skills().unwrap();
    let report = FsSkillInstaller.install(&config, &skills).unwrap();
    assert_eq!(report.written.len(), 6);
    for skill in &skills {
        let file = config.join("skills").join(&skill.name).join("SKILL.md");
        assert_eq!(fs::read_to_string(&file).unwrap(), skill.content);
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn installing_twice_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("claude");
    let skills = vec![skill("a", "one"), skill("b", "two")];
    FsSkillInstaller.install(&config, &skills).unwrap();
    let file = config.join("skills/a/SKILL.md");
    let before = fs::metadata(&file).unwrap().modified().unwrap();
    let report = FsSkillInstaller.install(&config, &skills).unwrap();
    assert_eq!(report.removed.len(), 0);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
    assert_eq!(names(&config), ["a", "b"]);
}

#[test]
fn a_changed_skill_is_rewritten() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("claude");
    FsSkillInstaller
        .install(&config, &[skill("a", "one")])
        .unwrap();
    FsSkillInstaller
        .install(&config, &[skill("a", "two")])
        .unwrap();
    let text = fs::read_to_string(config.join("skills/a/SKILL.md")).unwrap();
    assert!(text.contains("two"));
}

#[test]
fn it_removes_what_it_installed_and_the_pack_dropped_but_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("claude");
    let own = config.join("skills/mine");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("SKILL.md"), "the user's own skill").unwrap();
    FsSkillInstaller
        .install(&config, &[skill("a", "one"), skill("b", "two")])
        .unwrap();
    let report = FsSkillInstaller
        .install(&config, &[skill("a", "one")])
        .unwrap();
    assert_eq!(report.removed, [config.join("skills/b")]);
    assert_eq!(names(&config), ["a", "mine"]);
    assert_eq!(
        fs::read_to_string(own.join("SKILL.md")).unwrap(),
        "the user's own skill"
    );
}

#[test]
fn it_does_not_take_over_a_skill_it_did_not_install() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("claude");
    let own = config.join("skills/a");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("SKILL.md"), "the user's own skill").unwrap();
    let error = FsSkillInstaller
        .install(&config, &[skill("a", "one")])
        .unwrap_err();
    assert!(
        error.to_string().contains("not installed by Fogón"),
        "{error}"
    );
    assert_eq!(
        fs::read_to_string(own.join("SKILL.md")).unwrap(),
        "the user's own skill"
    );
}

#[test]
fn it_refuses_to_write_through_a_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("claude");
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(&config).unwrap();
    symlink(&elsewhere, config.join("skills")).unwrap();
    assert!(
        FsSkillInstaller
            .install(&config, &[skill("a", "one")])
            .is_err()
    );
    assert!(fs::read_dir(&elsewhere).unwrap().next().is_none());
}

#[test]
fn the_use_case_installs_the_pack_in_every_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = vec![tmp.path().join("one"), tmp.path().join("two")];
    let reports = install_skills(&EmbeddedSkillPack, &FsSkillInstaller, &dirs).unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(names(&dirs[1]).len(), 6);
}
