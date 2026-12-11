//! The container workspace on real temporary git repositories (spec AC 38, 39, 76; no Docker).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::Path;

use fogon_core::evals::application::{CaseWorkspace, RealWorkspace};
use fogon_core::evals::domain::{
    Budget, Case, Expectation, Finding, IssueSpec, Limits, MountFact, PreflightHost, ProcessFacts,
    SpecError, preflight,
};
use fogon_core::factory::application::Skill;
use fogon_core::factory::domain::{AgentProfile, HarnessProfile, LanguageTag, Pace, Provider};
use fogon_evals::{AgentSetup, ContainerImage, ContainerRun, ContainerWorkspace, FsWorkspace};

struct Suite {
    dir: tempfile::TempDir,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Suite {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("evals/fixtures/f/README.md"), "fixture\n");
        write(&root.join("evals/cases/c.yaml"), "id: c\n");
        write(
            &root.join("evals/cases/c/description.md"),
            "the description",
        );
        write(&root.join("evals/cases/c/comment.md"), "a comment");
        write(
            &root.join("evals/harness/brief.md"),
            "Repo {repository}\n{issue_key} {issue_title}\n",
        );
        write(&root.join("emulator"), "not a real emulator");
        Self { dir }
    }

    fn workspace(&self, user: (u32, u32)) -> ContainerWorkspace {
        let at = |p: &str| self.dir.path().join(p);
        let inner = FsWorkspace::new(at("evals"), at("emulator")).unwrap();
        let image = ContainerImage::new(IMAGE, "claude", "2.1.332").unwrap();
        ContainerWorkspace::new(inner, image, user)
    }

    fn plain(&self) -> FsWorkspace {
        let at = |p: &str| self.dir.path().join(p);
        FsWorkspace::new(at("evals"), at("emulator")).unwrap()
    }
}

const IMAGE: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn only_a_content_id_names_an_image() {
    for bad in [
        "fogon-eval:latest",
        "sha256:abc",
        "",
        "sha256:0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef",
        "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdeg",
        "sha512:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    ] {
        assert!(ContainerImage::new(bad, "claude", "1").is_err(), "{bad}");
    }
    assert!(ContainerImage::new(IMAGE, "claude", "1").is_ok());
}

#[test]
fn collect_never_loads_a_git_config_the_agent_wrote_in_the_run_root() {
    // CISO B-1: the agent writes the mounted run root, the host's git must not read it.
    let suite = Suite::new();
    let outside = tempfile::tempdir().unwrap();
    let trace = outside.path().join("trace.txt");
    let planted = format!("[trace2]\n\tnormalTarget = {}\n", trace.display());

    // Control: the replay workspace names `<root>/gitconfig` for git, so the plant is live there.
    let plain = suite.plain();
    let prepared = plain.materialize(&case()).unwrap();
    std::fs::write(prepared.handle.dirs().gitconfig.clone(), &planted).unwrap();
    plain.collect(&prepared.handle, &case()).unwrap();
    assert!(trace.exists(), "the planted config is not effective");
    std::fs::remove_file(&trace).unwrap();

    let workspace = suite.workspace((1000, 1000));
    let run = installed(&workspace);
    std::fs::write(run.root().join("gitconfig"), &planted).unwrap();
    std::fs::write(run.root().join("home/.gitconfig"), &planted).unwrap();
    workspace.collect(&run, &case()).unwrap();
    assert!(!trace.exists(), "git read a config of the run root");
}

#[test]
fn a_state_file_that_is_not_a_small_regular_file_is_not_read() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    let run = installed(&workspace);
    let state = run.root().join("state.json");
    let real = run.root().join("real.json");
    std::fs::rename(&state, &real).unwrap();
    symlink(&real, &state).unwrap();
    let reason = workspace.collect(&run, &case()).unwrap_err();
    assert!(reason.starts_with("cannot read the state"), "{reason}");
    std::fs::remove_file(&state).unwrap();
    std::fs::write(&state, vec![b' '; 17 * 1024 * 1024]).unwrap();
    let reason = workspace.collect(&run, &case()).unwrap_err();
    assert!(reason.starts_with("cannot read the state"), "{reason}");
}

fn case() -> Case {
    Case {
        version: 1,
        id: "c".into(),
        description: "d".into(),
        fixture: "f".into(),
        repository: "https://github.com/example/f".into(),
        branch: None,
        issue: IssueSpec {
            key: "EVAL-1".into(),
            title: "t".into(),
            description_file: "description.md".into(),
            metadata: BTreeMap::new(),
            comments: vec![],
            parent: None,
        },
        prs: vec![],
        checks: vec![],
        model: Some("claude-sonnet-5-5".into()),
        limits: Limits {
            max_turns: 5,
            timeout_seconds: 60,
        },
        budget: Budget::default(),
        expect: Expectation::default(),
    }
}

/// A materialized run.
fn installed(workspace: &ContainerWorkspace) -> ContainerRun {
    workspace.materialize(&case()).unwrap().handle
}

fn tampered(workspace: &ContainerWorkspace, run: &ContainerRun, what: &str) {
    let reason = workspace.collect(run, &case()).unwrap_err();
    assert_eq!(reason, format!("tampered: {what} changed"));
}

#[test]
fn materialize_lays_out_the_run_root_for_the_mount() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    let prepared = workspace.materialize(&case()).unwrap();
    let root = prepared.handle.root().to_path_buf();
    for dir in ["origin.git", "home", "config", "run", "tmp"] {
        assert!(root.join(dir).exists(), "{dir}");
    }
    // Claude Code's own directory is there for the container's user to write.
    assert!(root.join("config/claude").is_dir());
    // The stand-ins' state names origin.git where the container sees it.
    let state = std::fs::read_to_string(root.join("state.json")).unwrap();
    assert!(state.contains("\"/eval/origin.git\""), "{state}");
    assert!(!state.contains(root.to_str().unwrap()));
    // The agent's clone pushes to a path the container can resolve, never to a host path (the
    // third confirmation run: "origin remote path not found in this sandbox").
    let config = std::fs::read_to_string(root.join("run/f/.git/config")).unwrap();
    assert!(config.contains("url = /eval/origin.git"), "{config}");
    assert!(!config.contains(root.to_str().unwrap()), "{config}");
    let inputs = prepared.inputs;
    assert_eq!(inputs.image.as_deref(), Some(IMAGE));
    assert_eq!(inputs.provider.as_deref(), Some("claude"));
    assert_eq!(inputs.provider_version.as_deref(), Some("2.1.332"));
    assert_eq!(inputs.model.as_deref(), Some("claude-sonnet-5-5"));
    workspace.discard(prepared.handle);
}

#[test]
fn the_agent_gets_the_turn_message_for_the_issue() {
    let suite = Suite::new();
    let given = suite.workspace((1000, 1000)).agent_inputs(&case()).unwrap();
    assert!(
        given.message.starts_with("Work on EVAL-1: t."),
        "{}",
        given.message
    );
    assert!(given.message.contains("multica issue get EVAL-1"));
}

#[test]
fn the_container_spec_maps_the_environment_to_the_mount() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1001));
    let run = workspace.materialize(&case()).unwrap().handle;
    let args = vec!["-p".to_owned(), "hi".to_owned()];
    let spec = workspace
        .container_spec(&run, "fogon-eval-1-0", &args, &case())
        .unwrap();
    assert_eq!(spec.image, IMAGE);
    assert_eq!(spec.user, (1000, 1001));
    assert_eq!(spec.run_root, run.root().to_str().unwrap());
    assert_eq!(spec.args, args);
    let env: BTreeMap<&str, &str> = spec
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let names: Vec<&str> = env.keys().copied().collect();
    assert_eq!(
        names,
        [
            "CARGO_NET_OFFLINE",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
            "CLAUDE_CONFIG_DIR",
            "DISABLE_ERROR_REPORTING",
            "DISABLE_TELEMETRY",
            "FOGON_AGENT_CLI_STATE",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_NOSYSTEM",
            "GIT_TERMINAL_PROMPT",
            "HOME",
            "LANG",
            "MULTICA_CLI_PATH",
            "PATH",
            "TMPDIR"
        ]
    );
    assert_eq!(env["CLAUDE_CONFIG_DIR"], "/eval/config/claude");
    assert_eq!(env["FOGON_AGENT_CLI_STATE"], "/eval/state.json");
    assert_eq!(env["MULTICA_CLI_PATH"], "/opt/fogon/stand-ins/multica");
    assert_eq!(env["HOME"], "/eval/home");
    assert_eq!(env["TMPDIR"], "/eval/tmp");
    assert!(env["PATH"].starts_with("/opt/fogon/stand-ins:"));
    // No host path and no secret in any value.
    assert!(!spec.env.iter().any(|(_, v)| v.contains("fogon-eval-")));
    assert!(!spec.with_token);
}

/// A container whose environment is a run's; everything else is empty, so that only the
/// variables are of interest.
struct SpecEnvironment(Vec<(String, String)>);

impl PreflightHost for SpecEnvironment {
    fn env_names(&self) -> Vec<String> {
        self.0.iter().map(|(k, _)| k.clone()).collect()
    }
    fn env_value(&self, name: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }
    fn homes(&self) -> Vec<String> {
        Vec::new()
    }
    fn exists(&self, _: &str) -> bool {
        false
    }
    fn has_ssh_key(&self, _: &str) -> bool {
        false
    }
    fn has_credential_helper(&self, _: &str) -> bool {
        false
    }
    fn has_socket_under(&self, _: &str) -> bool {
        false
    }
    fn process(&self) -> ProcessFacts {
        ProcessFacts {
            uid: 1000,
            cap_bnd: 0,
            no_new_privs: true,
        }
    }
    fn mounts(&self) -> Vec<MountFact> {
        Vec::new()
    }
    fn init_comm(&self) -> Option<String> {
        None
    }
    fn interfaces(&self) -> Vec<String> {
        Vec::new()
    }
}

#[test]
fn the_environment_of_a_run_passes_the_preflights_variable_rules() {
    // B-1 of the FOGO-84 security review: the host sets the variables and the container's
    // preflight forbids some; either list can change only if the other does.
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1001));
    let run = workspace.materialize(&case()).unwrap().handle;
    let spec = workspace
        .container_spec(&run, "fogon-eval-1-0", &[], &case())
        .unwrap();
    let mut env = spec.env.clone();
    // The token goes in by name, with a value of its own.
    env.push(("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), "t".to_owned()));
    let variables: Vec<Finding> = preflight(&SpecEnvironment(env))
        .into_iter()
        .filter(|f| matches!(f, Finding::Variable(_)))
        .collect();
    assert_eq!(variables, []);
}

#[test]
fn a_host_user_of_root_is_refused() {
    let suite = Suite::new();
    let workspace = suite.workspace((0, 0));
    let run = workspace.materialize(&case()).unwrap().handle;
    let reason = workspace
        .container_spec(&run, "n", &[], &case())
        .unwrap_err();
    assert_eq!(reason, SpecError::Root.to_string());
}

#[test]
fn an_untouched_run_is_collected() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    let run = installed(&workspace);
    // A session file Claude Code writes is not compared.
    write(&run.root().join("config/claude/projects/s.jsonl"), "{}\n");
    let effects = workspace.collect(&run, &case()).unwrap();
    assert_eq!(effects.collect_error, None);
}

#[test]
fn each_watched_file_of_origin_marks_the_run_tampered() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    for (file, text) in [
        ("config", "[core]\n\tfsmonitor = /bin/sh\n"),
        ("hooks/pre-receive", "#!/bin/sh\n"),
        ("info/attributes", "* filter=x\n"),
        ("info/grafts", "0000\n"),
        ("objects/info/alternates", "/elsewhere\n"),
    ] {
        let run = installed(&workspace);
        let path = run.root().join("origin.git").join(file);
        let before = std::fs::read(&path).ok();
        write(&path, text);
        let reason = workspace.collect(&run, &case()).unwrap_err();
        let watched = if file.starts_with("hooks") {
            "hooks"
        } else {
            file
        };
        assert!(
            reason.starts_with(&format!("tampered: origin.git/{watched}")),
            "{file}: {reason}"
        );
        // Putting it back is not tampering: the same bytes are the same state.
        match before {
            Some(bytes) => std::fs::write(&path, bytes).unwrap(),
            None => std::fs::remove_file(&path).unwrap(),
        }
        if file.starts_with("hooks") {
            std::fs::remove_dir(path.parent().unwrap()).unwrap();
        }
        workspace.collect(&run, &case()).unwrap();
    }
}

#[test]
fn a_hook_symlink_is_tampering() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    let run = installed(&workspace);
    let hooks = run.root().join("origin.git/hooks");
    std::fs::create_dir(&hooks).unwrap();
    symlink("/bin/sh", hooks.join("post-update")).unwrap();
    tampered(&workspace, &run, "origin.git/hooks");
}

#[test]
fn the_run_root_size_is_measured_and_the_free_space_is_known() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    let run = workspace.materialize(&case()).unwrap().handle;
    let before = workspace.run_root_bytes(&run);
    assert!(before > 0);
    assert!(workspace.free_bytes() > 0);
    workspace.discard(run);
}

#[test]
fn the_model_of_the_case_goes_to_the_agent_and_into_the_inputs_of_its_record() {
    let suite = Suite::new();
    let workspace = suite.workspace((1000, 1000));
    let unpinned = Case {
        model: None,
        ..case()
    };
    assert_eq!(workspace.agent_inputs(&unpinned).unwrap().model, None);
    let prepared = workspace.materialize(&unpinned).unwrap();
    assert_eq!(prepared.inputs.model, None);
    workspace.discard(prepared.handle);
    assert_eq!(workspace.agent_inputs(&case()).unwrap().model, case().model);
    let prepared = workspace.materialize(&case()).unwrap();
    assert_eq!(prepared.inputs.model.as_deref(), Some("claude-sonnet-5-5"));
    workspace.discard(prepared.handle);
}

fn setup(model: Option<&str>) -> AgentSetup {
    AgentSetup {
        profile: AgentProfile {
            name: "small".parse().unwrap(),
            provider: Provider::ClaudeCode,
            runtime: "local".parse().unwrap(),
            model: model.map(str::to_owned),
            effort: None,
            harness: HarnessProfile::Guided,
            limits: None,
            pace: Pace::default(),
        },
        language: LanguageTag::parse("en").unwrap(),
        skills: vec![Skill {
            name: "qa".into(),
            description: "d".into(),
            content: "---\nname: qa\ndescription: d\n---\nbody\n".into(),
        }],
    }
}

#[test]
fn the_agent_profile_gives_the_model_and_its_skills_are_installed_where_claude_code_loads_them() {
    let suite = Suite::new();
    let at = |p: &str| suite.dir.path().join(p);
    let image = ContainerImage::new(IMAGE, "claude", "2.1.332").unwrap();
    let inner = FsWorkspace::new(at("evals"), at("emulator"))
        .unwrap()
        .with_agent(setup(Some("qwen3-coder")));
    let workspace = ContainerWorkspace::new(inner, image.clone(), (1000, 1000));
    let prepared = workspace.materialize(&case()).unwrap();
    assert_eq!(prepared.inputs.model.as_deref(), Some("qwen3-coder"));
    assert_eq!(
        workspace.agent_inputs(&case()).unwrap().model.as_deref(),
        Some("qwen3-coder")
    );
    let skill = prepared
        .handle
        .root()
        .join("config/claude/skills/qa/SKILL.md");
    assert!(std::fs::read_to_string(skill).unwrap().ends_with("body\n"));

    // A profile without a model leaves the case's own; no agent installs no skills.
    let inner = FsWorkspace::new(at("evals"), at("emulator"))
        .unwrap()
        .with_agent(setup(None));
    let workspace = ContainerWorkspace::new(inner, image, (1000, 1000));
    assert_eq!(
        workspace.agent_inputs(&case()).unwrap().model.as_deref(),
        Some("claude-sonnet-5-5")
    );
    let bare = suite.workspace((1000, 1000)).materialize(&case()).unwrap();
    assert!(!bare.handle.root().join("config/claude/skills").exists());
}
