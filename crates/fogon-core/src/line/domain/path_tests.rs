use super::shown_path;

const WORK: Option<&str> = Some("/w/r/x");

fn shown(raw: &str, work_dir: Option<&str>) -> Option<String> {
    shown_path(raw, false, work_dir).map(|path| path.as_str().to_owned())
}

#[test]
fn shows_relative_and_contained_absolute_paths() {
    assert_eq!(shown("src/a.rs", WORK).as_deref(), Some("src/a.rs"));
    assert_eq!(shown("/w/r/x/src/a.rs", WORK).as_deref(), Some("src/a.rs"));
    for ok in [
        "src/components/UserProfile/index.ts",
        "fogon/crates/fogon-multica-emulator/src/api.rs",
        "fogon/crates/fogon-core/src/shared/domain/untrusted.rs",
        ".fogon/specs/FOGO-92.md",
    ] {
        assert_eq!(shown(ok, WORK).as_deref(), Some(ok), "{ok}");
    }
}

#[test]
fn refuses_paths_outside_the_work_directory() {
    for raw in [
        "/w/rx/a",
        "/w/r/x",
        "/w/r/x/",
        "/w/r/xy/a.rs",
        "/etc/passwd",
        "~/.ssh/known",
        "/w/r/x/../y/a.rs",
        "../a.rs",
        "src/../../a.rs",
        "src//a.rs",
        "./a.rs",
        "/w/r/x//a.rs",
    ] {
        assert_eq!(shown(raw, WORK), None, "{raw}");
    }
}

#[test]
fn degenerate_work_directories_are_unknown() {
    let long = format!("/{}/a/b", "d".repeat(513));
    let mut dirs = vec![
        None,
        Some(""),
        Some("w/r/x"),
        Some("/"),
        Some("/Users"),
        Some("/Users/someone"),
        Some("/home/someone"),
        Some("/root"),
        Some("/var/root"),
        Some("/w/r/x/"),
        Some("/w//x"),
        Some("/w/./x"),
        Some("/w/r/../x"),
    ];
    dirs.push(Some(long.as_str()));
    for dir in dirs {
        assert_eq!(shown("/w/r/x/src/a.rs", dir), None, "{dir:?}");
        assert_eq!(shown("src/a.rs", dir), None, "{dir:?}");
    }
}

#[test]
fn refuses_cut_long_or_odd_paths() {
    assert_eq!(shown_path("src/a.rs", true, WORK), None);
    assert_eq!(shown(&"a/".repeat(150), WORK), None);
    assert_eq!(shown(&format!("src/{}", "b".repeat(24)), WORK), None);
    assert_eq!(shown("src/ghp_abc/a.rs", WORK), None);
    assert_eq!(shown("src/a b.rs", WORK), None);
    assert_eq!(shown("src/ñ.rs", WORK), None);
    assert_eq!(shown("", WORK), None);
}

#[test]
fn refuses_names_on_the_deny_list() {
    for name in [
        ".env",
        ".env.local",
        "server.pem",
        "tls.key",
        "id_ed25519",
        ".ssh",
        ".gnupg",
        ".aws",
        ".netrc",
        ".npmrc",
        ".pypirc",
        "credentials.json",
        "secrets.yaml",
        "cert.p12",
        "fogond.json",
        ".claude",
        "keychain.db",
        "ID_RSA",
    ] {
        assert_eq!(shown(&format!("src/{name}"), WORK), None, "{name}");
        assert_eq!(shown(&format!("{name}/a"), WORK), None, "{name}");
    }
    assert_eq!(
        shown("src/environment.rs", WORK).as_deref(),
        Some("src/environment.rs")
    );
}

#[test]
fn a_secret_split_by_slashes_is_refused() {
    // Built from halves: no secret-shaped literal in the source.
    let aws = [
        concat!("wJalrXUtn", "FEMI"),
        "K7MDENG",
        concat!("bPxRfi", "CY"),
    ];
    let url = [concat!("Ab3_x-", "Y9kQ"), concat!("Zr-4_", "pW1"), "q"];
    let two = [
        "a",
        concat!("Ab3dE", "f9hIj"),
        concat!("Kl4mN", "o8pQr"),
        "x.rs",
    ];
    for parts in [&aws[..], &url[..], &two[..]] {
        let raw = format!("/w/r/x/{}", parts.join("/"));
        assert_eq!(shown(&raw, WORK), None, "{raw}");
        assert_eq!(shown(&parts.join("/"), WORK), None);
    }
    // A plain segment breaks the run.
    assert_eq!(
        shown("Ab3dEf9h/src/Kl4mNo8p", WORK).as_deref(),
        Some("Ab3dEf9h/src/Kl4mNo8p")
    );
}
