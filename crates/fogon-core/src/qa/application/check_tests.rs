use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::qa::domain::{Emulators, MulticaEmulator, Scenario, Step};

#[derive(Default)]
pub(super) struct Fs {
    entries: BTreeMap<PathBuf, (PathKind, Option<PathBuf>, String)>,
}

impl Fs {
    fn add(&mut self, path: &str, kind: PathKind, canonical: Option<&str>, content: &str) {
        self.entries.insert(
            PathBuf::from(path),
            (kind, canonical.map(PathBuf::from), content.to_owned()),
        );
    }
    fn file(&mut self, path: &str, content: &str) {
        self.add(path, PathKind::File, None, content);
    }
    fn dir(&mut self, path: &str) {
        self.add(path, PathKind::Dir, None, "");
    }
}

impl QaFilesystem for Fs {
    fn working_dir(&self) -> Result<PathBuf, String> {
        Ok(PathBuf::from("/run"))
    }
    fn canonicalize(&self, path: &Path) -> Result<PathBuf, String> {
        let path = if path.is_relative() {
            Path::new("/run").join(path)
        } else {
            path.to_path_buf()
        };
        match self.entries.get(&path) {
            Some((_, Some(real), _)) => Ok(real.clone()),
            Some(_) => Ok(path),
            None => Err("does not exist".to_owned()),
        }
    }
    fn kind(&self, path: &Path) -> PathKind {
        let path = if path.is_relative() {
            Path::new("/run").join(path)
        } else {
            path.to_path_buf()
        };
        self.entries.get(&path).map_or(PathKind::Missing, |e| e.0)
    }
    fn read_scenario(&self, path: &Path, max: usize) -> Result<String, String> {
        let text = self
            .entries
            .get(path)
            .map(|e| e.2.clone())
            .ok_or("unreadable")?;
        if text.len() > max {
            Err("too large".to_owned())
        } else {
            Ok(text)
        }
    }
}

/// The "file text" is the scenario name; the parser builds a scenario from it.
struct Parser;

impl ScenarioParser for Parser {
    fn parse_scenario(&self, text: &str) -> Result<Scenario, String> {
        if text == "broken" {
            return Err("YAML syntax error".to_owned());
        }
        let (name, seed) = text.split_once('|').unwrap_or((text, "seed.json"));
        Ok(Scenario {
            version: 1,
            name: name.to_owned(),
            emulators: Emulators {
                multica: Some(MulticaEmulator {
                    seed: seed.to_owned(),
                }),
                provider: None,
            },
            files: vec![],
            repos: vec![],
            path_links: BTreeMap::new(),
            env: BTreeMap::new(),
            steps: vec![Step {
                name: "s".to_owned(),
                run: vec!["fogon".to_owned()],
                cwd: None,
                tty: false,
                input: vec![],
                interrupt_after_ms: None,
                timeout_s: None,
                expect: None,
            }],
        })
    }
}

pub(super) fn fs() -> Fs {
    let mut fs = Fs::default();
    for d in ["/run", "/run/head", "/run/base"] {
        fs.dir(d);
    }
    fs.file("/run/head/a.yaml", "alpha");
    fs.file("/run/head/b.yaml", "beta");
    fs.file("/run/head/seed.json", "");
    fs.file("/run/base/seed.json", "");
    fs
}

fn request(scenarios: &[&str]) -> RunRequest {
    RunRequest {
        scenarios: scenarios.iter().map(PathBuf::from).collect(),
        repo: PathBuf::from("head"),
        commit: "abcdef1".to_owned(),
        out: PathBuf::from("head/.fogon/tmp/out"),
        base: None,
        project: "fogon".to_owned(),
        branch: "fogon/FOGO-77".to_owned(),
    }
}

#[test]
fn only_an_issue_branch_and_a_plain_evidence_name_are_accepted() {
    for branch in ["develop", "qa/FOGO-1", "fogon/x"] {
        let mut r = request(&["head/a.yaml"]);
        r.branch = branch.to_owned();
        assert!(refusal(&r, &fs()).contains("--branch"), "{branch}");
    }
    for out in [
        "head/.fogon/tmp/Out",
        "head/.fogon/tmp/a_b",
        "head/.fogon/tmp/-a",
    ] {
        let mut r = request(&["head/a.yaml"]);
        r.out = PathBuf::from(out);
        assert!(refusal(&r, &fs()).contains("--out"), "{out}");
    }
}

fn refusal(request: &RunRequest, fs: &Fs) -> String {
    check_request(request, fs, &Parser)
        .err()
        .map_or_else(String::new, |r| r.to_string())
}

#[test]
fn valid_scenarios_come_back_validated() {
    let ok = check_request(&request(&["head/a.yaml", "head/b.yaml"]), &fs(), &Parser)
        .unwrap_or_default();
    assert_eq!(ok.len(), 2);
}

#[test]
fn commits_must_look_like_commits() {
    for bad in ["", "abc", "xyzxyzxyz", &"a".repeat(41)] {
        let mut r = request(&["head/a.yaml"]);
        r.commit = bad.to_owned();
        assert!(refusal(&r, &fs()).contains("commit"), "{bad}");
    }
}

#[test]
fn checkouts_must_be_inside_the_working_directory() {
    let mut f = fs();
    f.dir("/elsewhere");
    f.dir("/run/head/nested");
    let mut r = request(&["head/a.yaml"]);
    r.repo = PathBuf::from("/elsewhere");
    assert!(refusal(&r, &f).contains("--repo must be a directory inside"));
    let mut r = request(&["head/a.yaml"]);
    r.repo = PathBuf::from("/run");
    assert!(refusal(&r, &f).contains("--repo must be a directory inside"));
    // A symlinked checkout that resolves outside.
    f.add("/run/link", PathKind::Symlink, Some("/elsewhere"), "");
    let mut r = request(&["head/a.yaml"]);
    r.repo = PathBuf::from("link");
    assert!(refusal(&r, &f).contains("--repo must be a directory inside"));
    f.add("/run/head/file", PathKind::File, None, "");
    let mut r = request(&["head/a.yaml"]);
    r.repo = PathBuf::from("head/file");
    assert!(refusal(&r, &f).contains("--repo is not a directory"));
}

#[test]
fn a_base_cannot_be_inside_the_repo_or_the_reverse() {
    let mut f = fs();
    f.dir("/run/head/nested");
    let mut r = request(&["head/a.yaml"]);
    r.base = Some((PathBuf::from("head/nested"), "abcdef1".to_owned()));
    assert!(refusal(&r, &f).contains("must not contain one another"));
    let mut r = request(&["head/a.yaml"]);
    r.base = Some((PathBuf::from("head"), "abcdef1".to_owned()));
    assert!(refusal(&r, &f).contains("must not contain one another"));
    let mut r = request(&["head/a.yaml"]);
    r.base = Some((PathBuf::from("base"), "abcdef1".to_owned()));
    assert!(check_request(&r, &f, &Parser).is_ok());
}

#[test]
fn scenario_files_must_be_regular_files_inside_a_checkout() {
    let mut f = fs();
    f.dir("/elsewhere");
    f.file("/elsewhere/x.yaml", "x");
    f.file("/run/outside.yaml", "x");
    f.add(
        "/run/head/sym.yaml",
        PathKind::Symlink,
        Some("/run/head/a.yaml"),
        "alpha",
    );
    f.add(
        "/run/head/viadir.yaml",
        PathKind::File,
        Some("/elsewhere/x.yaml"),
        "x",
    );
    f.add(
        "/run/head/big.yaml",
        PathKind::File,
        None,
        &"x".repeat(64 * 1024 + 1),
    );
    for (file, needle) in [
        ("head/sym.yaml", "not a symlink"),
        ("/elsewhere/x.yaml", "outside the checkouts"),
        ("outside.yaml", "outside the checkouts"),
        ("head/viadir.yaml", "outside the checkouts"),
        ("head/big.yaml", "too large"),
        ("head/missing.yaml", "regular file"),
    ] {
        assert!(refusal(&request(&[file]), &f).contains(needle), "{file}");
    }
}

#[test]
fn parse_and_validation_refusals_name_the_file_or_scenario() {
    let mut f = fs();
    f.file("/run/head/broken.yaml", "broken");
    assert!(refusal(&request(&["head/broken.yaml"]), &f).contains("YAML syntax error"));
    f.file("/run/head/bad.yaml", "Bad Name");
    assert!(refusal(&request(&["head/bad.yaml"]), &f).contains("scenario \"Bad Name\": name"));
}

#[test]
fn scenario_names_are_unique_in_a_run() {
    let mut f = fs();
    f.file("/run/head/c.yaml", "alpha");
    assert!(refusal(&request(&["head/a.yaml", "head/c.yaml"]), &f).contains("more than one"));
}

#[test]
fn sources_cannot_be_symlinks_or_reached_through_one() {
    let mut f = fs();
    f.file("/run/head/s1.yaml", "s1|link.json");
    f.add(
        "/run/head/link.json",
        PathKind::Symlink,
        Some("/home/u/.fogon/x"),
        "",
    );
    assert!(
        refusal(&request(&["head/s1.yaml"]), &f).contains("emulators.multica.seed: is a symlink")
    );
    f.file("/run/head/s2.yaml", "s2|dir/seed.json");
    f.add("/run/head/dir", PathKind::Symlink, Some("/etc"), "");
    assert!(refusal(&request(&["head/s2.yaml"]), &f).contains("symlink or reached through"));
    f.file("/run/head/s3.yaml", "s3|nothing.json");
    assert!(refusal(&request(&["head/s3.yaml"]), &f).contains("does not exist"));
    f.file("/run/head/s4.yaml", "s4|dir2");
    f.dir("/run/head/dir2");
    assert!(refusal(&request(&["head/s4.yaml"]), &f).contains("not a regular file"));
}

#[test]
fn sources_are_checked_against_the_base_too() {
    let mut f = fs();
    f.file("/run/head/s.yaml", "s|only-in-head.json");
    f.file("/run/head/only-in-head.json", "");
    let mut r = request(&["head/s.yaml"]);
    assert!(check_request(&r, &f, &Parser).is_ok());
    r.base = Some((PathBuf::from("base"), "abcdef1".to_owned()));
    assert!(refusal(&r, &f).contains("does not exist"));
    f.add(
        "/run/base/only-in-head.json",
        PathKind::Symlink,
        Some("/etc/passwd"),
        "",
    );
    assert!(refusal(&r, &f).contains("symlink"));
}
