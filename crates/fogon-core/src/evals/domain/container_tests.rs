#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use super::*;

#[test]
fn the_tag_changes_with_any_file_and_not_with_their_order() {
    let a: &[(&str, &[u8])] = &[("Dockerfile", b"FROM x"), ("Cargo.lock", b"1")];
    let swapped: &[(&str, &[u8])] = &[("Cargo.lock", b"1"), ("Dockerfile", b"FROM x")];
    let tag = image_tag(a);
    assert_eq!(tag.len(), 12);
    assert!(tag.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(tag, image_tag(swapped));
    assert_ne!(
        tag,
        image_tag(&[("Dockerfile", b"FROM y"), ("Cargo.lock", b"1")])
    );
    assert_ne!(
        tag,
        image_tag(&[("Dockerfile", b"FROM x"), ("Cargo.lock", b"2")])
    );
    assert_ne!(
        tag,
        image_tag(&[("Dockerfile", b"FROM x"), ("crates/a", b"1")])
    );
    // The same bytes under another path are another tree.
    assert_ne!(image_tag(&[("a", b"bc")]), image_tag(&[("ab", b"c")]));
}

#[test]
fn only_local_endpoints_are_trusted_with_the_token() {
    assert!(is_local_endpoint("unix:///var/run/docker.sock"));
    assert!(is_local_endpoint("npipe:////./pipe/docker_engine"));
    assert!(!is_local_endpoint("tcp://10.0.0.5:2375"));
    assert!(!is_local_endpoint("ssh://user@host"));
    assert!(!is_local_endpoint(""));
}

#[test]
fn a_token_is_trimmed_and_its_errors_never_hold_the_value() {
    let ok = parse_token("  sk-ant-oat01-abc\r\n").unwrap();
    assert_eq!(ok.expose(), "sk-ant-oat01-abc");
    assert_eq!(parse_token("\r\n").unwrap_err(), TokenProblem::Empty);
    assert_eq!(
        parse_token("sk-ant-oat01 abc").unwrap_err(),
        TokenProblem::Whitespace
    );
    let wrong = parse_token("mul_SECRETVALUE").unwrap_err();
    assert_eq!(wrong, TokenProblem::Prefix);
    assert!(!wrong.to_string().contains("SECRETVALUE"));
}

struct Context {
    set: Vec<&'static str>,
    user: Option<&'static str>,
}

impl HostContext for Context {
    fn is_set(&self, name: &str) -> bool {
        self.set.contains(&name)
    }
    fn any_with_prefix(&self, prefix: &str) -> bool {
        self.set.iter().any(|n| n.starts_with(prefix))
    }
    fn os_user(&self) -> Option<String> {
        self.user.map(str::to_owned)
    }
}

#[test]
fn each_agent_marker_and_the_agents_account_refuse() {
    for marker in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "MULTICA_CLI_PATH",
        "MULTICA_TASK_ID",
        "MULTICA_AGENT_NAME",
        "MULTICA_AGENT_ID",
        "MULTICA_DAEMON_ID",
        "FOGON_AGENT_CLI_STATE",
    ] {
        let context = Context {
            set: vec![marker],
            user: Some("andrew"),
        };
        assert_eq!(
            refuse_agent_context(&context).as_deref(),
            Some(
                format!("real runs cannot start inside an agent session ({marker} is set)")
                    .as_str()
            ),
            "{marker}"
        );
    }
    let agent = Context {
        set: vec![],
        user: Some("fogon"),
    };
    assert!(
        refuse_agent_context(&agent)
            .unwrap()
            .contains("agents' account")
    );
    let human = Context {
        set: vec!["PATH"],
        user: Some("andrew"),
    };
    assert_eq!(refuse_agent_context(&human), None);
}

#[test]
fn a_human_shell_with_the_multica_settings_is_not_an_agent_session() {
    // Andrew's own shell carries the Multica CLI's settings; only an agent carries a task.
    let human = Context {
        set: vec![
            "MULTICA_URL",
            "MULTICA_WORKSPACE",
            "MULTICA_WORKSPACE_ID",
            "MULTICA_TOKEN",
        ],
        user: Some("andrew"),
    };
    assert_eq!(refuse_agent_context(&human), None);
}

#[test]
fn an_os_user_that_cannot_be_told_refuses() {
    let context = Context {
        set: vec![],
        user: None,
    };
    assert_eq!(
        refuse_agent_context(&context).as_deref(),
        Some("cannot tell the OS user")
    );
}

#[test]
fn a_run_root_that_could_add_mount_options_is_refused() {
    for root in [
        "/h/run,readonly",
        "/h/\"run",
        "/h/a=b",
        "/h/run\n",
        "/h/run\u{7}",
    ] {
        assert_eq!(
            ContainerSpec::new("n", "fogon-eval:t", (501, 20), root, &[]).unwrap_err(),
            SpecError::RunRoot,
            "{root:?}"
        );
    }
    assert!(ContainerSpec::new("n", "fogon-eval:t", (501, 20), "/h/my run-1/x", &[]).is_ok());
}

#[test]
fn a_spec_for_root_is_refused_and_the_token_is_only_a_flag() {
    assert_eq!(
        ContainerSpec::new("n", "fogon-eval:t", (0, 0), "/h/run", &[]).unwrap_err(),
        SpecError::Root
    );
    let spec = ContainerSpec::new(
        "n",
        "fogon-eval:t",
        (501, 20),
        "/h/run",
        &["--preflight-only"],
    )
    .unwrap();
    assert!(!spec.with_token);
    assert!(spec.with_token().with_token);
}

#[test]
fn the_cli_version_is_compared_as_numbers() {
    // AC 55
    for old in ["2.1.331", "2.1.40", "2.0.999", "1.9.9999", "2.1"] {
        assert!(!cli_version_is_enough(old), "{old}");
    }
    for fine in ["2.1.332", "2.2.0", "3.0", "2.1.332.0", "10.0.0"] {
        assert!(cli_version_is_enough(fine), "{fine}");
    }
    for unreadable in [
        "",
        "x",
        "2",
        "2.1.",
        "2..1",
        "2.1.3-beta",
        "2.1.332 ",
        "1.2.3.4.5",
    ] {
        assert!(!cli_version_is_enough(unreadable), "{unreadable:?}");
        assert!(!is_cli_version(unreadable), "{unreadable:?}");
    }
    assert!(is_cli_version("2.1.332"));
}
