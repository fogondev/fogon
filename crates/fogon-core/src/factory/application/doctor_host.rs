use super::doctor::{Check, CheckStatus};
use super::plan::safe;
use super::runtime_port::{
    ForeignOwner, LoginSource, LoginState, LoginStatus, ProviderState, RoleLogin, RuntimeProvider,
};
use crate::factory::domain::{Factory, Provider, Role, Runtime};

/// What `doctor --host` asks: one runtime of the factory, probed from the machine it runs on.
pub struct HostTarget<'a> {
    /// The runtime whose agents are checked (of type `host`).
    pub runtime: &'a Runtime,
    /// The Fogón directory whose `roles/<role>/claude` are the role config dirs, as given.
    pub dir: &'a str,
    /// How to look at the machine.
    pub provider: &'a dyn RuntimeProvider,
}

/// The host checks of one runtime: the CLI of each provider its agents use and the login of each
/// role. Never prints raw output of a provider CLI: the port only returns validated values.
///
/// Returns the hints to print after the checks (they never change the outcome).
pub(super) fn host_checks(
    factory: &Factory,
    target: &HostTarget<'_>,
    checks: &mut Vec<Check>,
) -> Vec<String> {
    let mut hints = Vec::new();
    host_checks_into(factory, target, checks, &mut hints);
    hints
}

fn host_checks_into(
    factory: &Factory,
    target: &HostTarget<'_>,
    checks: &mut Vec<Check>,
    hints: &mut Vec<String>,
) {
    let agents: Vec<_> = factory
        .agents()
        .iter()
        .filter(|agent| agent.runtime == target.runtime.name)
        .collect();
    if agents.is_empty() {
        checks.push(passed(
            "host".to_owned(),
            format!("no agent uses runtime {}", target.runtime.name.as_str()),
        ));
        return;
    }
    let mut providers: Vec<Provider> = Vec::new();
    for agent in &agents {
        if !providers.contains(&agent.provider) {
            providers.push(agent.provider);
        }
    }
    let statuses = target.provider.status(&providers);
    for provider in providers {
        let state = statuses
            .iter()
            .find(|status| status.provider == provider)
            .map_or_else(
                || ProviderState::Failed("no answer from the host runtime".to_owned()),
                |status| status.state.clone(),
            );
        let installed = matches!(state, ProviderState::Installed { .. });
        checks.push(cli_check(provider, state));
        if installed && provider == Provider::ClaudeCode {
            let roles: Vec<Role> = Role::ALL
                .into_iter()
                .filter(|role| {
                    agents
                        .iter()
                        .any(|a| a.role == *role && a.provider == provider)
                })
                .collect();
            login_checks(target, provider, &roles, checks, hints);
        }
    }
}

fn passed(name: String, detail: String) -> Check {
    Check {
        name,
        status: CheckStatus::Passed(detail),
    }
}

fn failed(name: String, reason: String) -> Check {
    Check {
        name,
        status: CheckStatus::Failed(reason),
    }
}

fn cli_check(provider: Provider, state: ProviderState) -> Check {
    let id = provider.id();
    let name = format!("host {id} CLI");
    match state {
        ProviderState::Installed { version } => passed(name, version),
        ProviderState::NotInstalled => failed(
            name,
            format!(
                "not installed ({} not found in PATH)",
                match provider {
                    Provider::ClaudeCode => "claude",
                    Provider::Codex => "codex",
                    Provider::Gemini => "gemini",
                }
            ),
        ),
        ProviderState::Unsupported => passed(
            name,
            "not checked: the host runtime only probes claude-code today".to_owned(),
        ),
        ProviderState::Failed(reason) => failed(name, format!("probe failed: {reason}")),
    }
}

fn login_checks(
    target: &HostTarget<'_>,
    provider: Provider,
    roles: &[Role],
    out: &mut Vec<Check>,
    hints: &mut Vec<String>,
) {
    let logins: Vec<RoleLogin> = roles
        .iter()
        .map(|&role| RoleLogin { role, provider })
        .collect();
    let statuses = target.provider.check_logins(&logins);
    let mut from_environment = 0;
    for login in &logins {
        let status = statuses.iter().find(|status| status.role == login.role);
        if let Some(ForeignOwner { owner, current }) = status.and_then(|s| s.foreign_owner) {
            hints.push(format!(
                "hint: {}/roles/{}/claude belongs to uid {owner}, not to the user running doctor (uid {current}): run doctor as the agents' user, for example: sudo -u <user> -i fogon doctor --host {}",
                safe(target.dir),
                login.role.id(),
                target.runtime.name.as_str()
            ));
        }
        let state = status.map_or_else(
            || LoginState::Failed("no answer from the host runtime".to_owned()),
            |status: &LoginStatus| status.state.clone(),
        );
        if matches!(
            state,
            LoginState::LoggedIn {
                source: LoginSource::Environment,
                ..
            }
        ) {
            from_environment += 1;
        }
        out.push(login_check(target.dir, *login, state));
    }
    if !logins.is_empty() && from_environment == logins.len() {
        out.push(passed(
            format!("host logins ({})", provider.id()),
            format!(
                "all {from_environment} roles log in with the same credential from this user's environment (such as CLAUDE_CODE_OAUTH_TOKEN), not with their own config dirs; if it is revoked or unset, every role is logged out"
            ),
        ));
    }
}

fn login_check(dir: &str, login: RoleLogin, state: LoginState) -> Check {
    let role = login.role.id();
    let name = format!("host login {role} ({})", login.provider.id());
    match state {
        LoginState::LoggedIn { method, source } => {
            let method = method.as_str();
            let detail = match source {
                LoginSource::Environment => format!(
                    "logged in ({method}), from the environment; its config dir alone is not logged in"
                ),
                LoginSource::ConfigDir => {
                    format!("logged in ({method}), its config dir alone is logged in too")
                }
                LoginSource::Unknown(reason) => {
                    format!("logged in ({method}), source unknown: {reason}")
                }
            };
            passed(name, detail)
        }
        LoginState::NotLoggedIn { method } => {
            failed(name, format!("not logged in ({})", method.as_str()))
        }
        LoginState::NoConfigDir(reason) => failed(
            name,
            format!("no config dir {}/roles/{role}/claude: {reason}", safe(dir)),
        ),
        LoginState::Unsupported => passed(
            name,
            "not checked: the host runtime only probes claude-code today".to_owned(),
        ),
        LoginState::Failed(reason) => failed(name, format!("probe failed: {reason}")),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use std::sync::Mutex;

    use super::*;
    use crate::factory::application::plan_tests::{World, draft};
    use crate::factory::application::runtime_port::{AuthMethod, ProviderStatus};
    use crate::factory::domain::RuntimeDraft;

    struct Fake {
        claude: ProviderState,
        logins: Vec<(Role, LoginState)>,
        asked: Mutex<Vec<RoleLogin>>,
        foreign: Option<(Role, ForeignOwner)>,
    }

    impl Fake {
        fn new(claude: ProviderState, logins: Vec<(Role, LoginState)>) -> Self {
            Self {
                claude,
                logins,
                asked: Mutex::default(),
                foreign: None,
            }
        }

        fn owned_by_another(mut self, role: Role, owner: u32, current: u32) -> Self {
            self.foreign = Some((role, ForeignOwner { owner, current }));
            self
        }

        fn all(state: &LoginState) -> Vec<(Role, LoginState)> {
            Role::ALL.map(|role| (role, state.clone())).to_vec()
        }
    }

    impl RuntimeProvider for Fake {
        fn status(&self, providers: &[Provider]) -> Vec<ProviderStatus> {
            providers
                .iter()
                .map(|&provider| ProviderStatus {
                    provider,
                    state: if provider == Provider::ClaudeCode {
                        self.claude.clone()
                    } else {
                        ProviderState::Unsupported
                    },
                })
                .collect()
        }

        fn check_logins(&self, logins: &[RoleLogin]) -> Vec<LoginStatus> {
            self.asked.lock().unwrap().extend_from_slice(logins);
            logins
                .iter()
                .filter_map(|login| {
                    let (_, state) = self.logins.iter().find(|(role, _)| *role == login.role)?;
                    Some(LoginStatus {
                        role: login.role,
                        provider: login.provider,
                        state: state.clone(),
                        foreign_owner: self
                            .foreign
                            .filter(|(role, _)| *role == login.role)
                            .map(|(_, owner)| owner),
                    })
                })
                .collect()
        }
    }

    fn installed() -> ProviderState {
        ProviderState::Installed {
            version: "2.1.337 (Claude Code)".into(),
        }
    }

    fn logged_in(source: LoginSource) -> LoginState {
        LoginState::LoggedIn {
            method: AuthMethod::new(Some("oauth_token")),
            source,
        }
    }

    fn not_logged_in() -> LoginState {
        LoginState::NotLoggedIn {
            method: AuthMethod::new(Some("none")),
        }
    }

    fn lines(world: &World, runtime: &str, dir: &str, fake: &Fake) -> Vec<String> {
        let runtime = world
            .factory
            .runtimes()
            .iter()
            .find(|r| r.name.as_str() == runtime)
            .unwrap();
        let target = HostTarget {
            runtime,
            dir,
            provider: fake,
        };
        let mut checks = Vec::new();
        host_checks(&world.factory, &target, &mut checks);
        checks
            .iter()
            .map(|check| match &check.status {
                CheckStatus::Passed(detail) => format!("ok   {}: {detail}", check.name),
                CheckStatus::Failed(reason) => format!("FAIL {}: {reason}", check.name),
                CheckStatus::Skipped(reason) => format!("skip {}: {reason}", check.name),
            })
            .collect()
    }

    #[test]
    fn a_role_dir_of_another_user_gets_a_hint_and_changes_nothing_else() {
        let world = World::new();
        let runtime = world.factory.runtimes().first().unwrap();
        let all_good = || Fake::all(&logged_in(LoginSource::Environment));
        let run = |fake: &Fake| {
            let target = HostTarget {
                runtime,
                dir: "/srv/fogon",
                provider: fake,
            };
            let mut checks = Vec::new();
            let hints = host_checks(&world.factory, &target, &mut checks);
            (checks, hints)
        };

        let plain = Fake::new(installed(), all_good());
        let (plain_checks, no_hints) = run(&plain);
        assert_eq!(no_hints, Vec::<String>::new());

        let foreign =
            Fake::new(installed(), all_good()).owned_by_another(Role::Developer, 501, 1000);
        let (checks, hints) = run(&foreign);
        assert_eq!(checks, plain_checks, "a hint is not a check");
        assert_eq!(
            hints,
            [format!(
                "hint: /srv/fogon/roles/developer/claude belongs to uid 501, not to the user running doctor (uid 1000): run doctor as the agents' user, for example: sudo -u <user> -i fogon doctor --host {}",
                runtime.name.as_str()
            )]
        );
    }

    #[test]
    fn roles_that_share_the_environment_credential_say_so_once() {
        let fake = Fake::new(installed(), Fake::all(&logged_in(LoginSource::Environment)));
        let lines = lines(&World::new(), "local", "/d", &fake);

        assert_eq!(lines.len(), 7, "{lines:?}");
        assert_eq!(lines[0], "ok   host claude-code CLI: 2.1.337 (Claude Code)");
        assert_eq!(
            lines[1],
            "ok   host login chief-of-staff (claude-code): logged in (oauth_token), from the environment; its config dir alone is not logged in"
        );
        assert!(lines[5].starts_with("ok   host login ciso (claude-code)"));
        assert!(lines[6].starts_with(
            "ok   host logins (claude-code): all 5 roles log in with the same credential from this user's environment"
        ));
        assert_eq!(fake.asked.lock().unwrap().len(), 5);
    }

    #[test]
    fn mixed_logins_print_each_state_and_no_shared_line() {
        let mut logins = Fake::all(&logged_in(LoginSource::Environment));
        logins[1].1 = logged_in(LoginSource::ConfigDir);
        logins[2].1 = logged_in(LoginSource::Unknown("timed out after 10 s".into()));
        logins[3].1 = LoginState::NoConfigDir("is a symlink".into());
        logins[4].1 = not_logged_in();
        let fake = Fake::new(installed(), logins);
        let lines = lines(&World::new(), "local", "/home/f/.fogon", &fake);

        assert_eq!(lines.len(), 6, "{lines:?}");
        assert!(
            lines[2].ends_with("logged in (oauth_token), its config dir alone is logged in too")
        );
        assert!(
            lines[3].ends_with("logged in (oauth_token), source unknown: timed out after 10 s")
        );
        assert_eq!(
            lines[4],
            "FAIL host login devops (claude-code): no config dir /home/f/.fogon/roles/devops/claude: is a symlink"
        );
        assert_eq!(
            lines[5],
            "FAIL host login ciso (claude-code): not logged in (none)"
        );
    }

    #[test]
    fn a_failed_probe_and_a_missing_answer_fail_the_role() {
        let mut logins = Fake::all(&not_logged_in());
        logins[0].1 = LoginState::Failed("timed out after 10 s".into());
        logins.remove(1);
        let fake = Fake::new(installed(), logins);
        let lines = lines(&World::new(), "local", "/d", &fake);

        assert_eq!(
            lines[1],
            "FAIL host login chief-of-staff (claude-code): probe failed: timed out after 10 s"
        );
        assert_eq!(
            lines[2],
            "FAIL host login architect (claude-code): probe failed: no answer from the host runtime"
        );
    }

    #[test]
    fn a_missing_cli_is_one_line_and_no_login_is_probed() {
        for (state, line) in [
            (
                ProviderState::NotInstalled,
                "FAIL host claude-code CLI: not installed (claude not found in PATH)",
            ),
            (
                ProviderState::Failed("exit 3".into()),
                "FAIL host claude-code CLI: probe failed: exit 3",
            ),
        ] {
            let fake = Fake::new(state.clone(), Fake::all(&not_logged_in()));
            let lines = lines(&World::new(), "local", "/d", &fake);
            assert_eq!(lines, [line]);
            assert!(fake.asked.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn a_runtime_without_agents_says_so() {
        let mut draft = draft();
        draft.runtimes.push(RuntimeDraft {
            name: "spare".into(),
            kind: Some("host".into()),
            machine: Some("m2".into()),
        });
        let fake = Fake::new(installed(), vec![]);
        let lines = lines(&World::with(draft), "spare", "/d", &fake);

        assert_eq!(lines, ["ok   host: no agent uses runtime spare"]);
        assert!(fake.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn another_provider_is_not_checked_and_only_claude_roles_are_probed() {
        let mut draft = draft();
        draft.providers.push("codex".into());
        draft.agents[1].provider = "codex".into();
        let fake = Fake::new(installed(), Fake::all(&logged_in(LoginSource::Environment)));
        let lines = lines(&World::with(draft), "local", "/d", &fake);

        assert_eq!(lines.len(), 7, "{lines:?}");
        assert!(
            lines.contains(
                &"ok   host codex CLI: not checked: the host runtime only probes claude-code today"
                    .to_owned()
            )
        );
        let asked = fake.asked.lock().unwrap();
        assert_eq!(asked.len(), 4);
        assert!(asked.iter().all(|l| l.role != Role::Architect));
    }

    #[test]
    fn the_dir_is_quoted_when_it_is_not_plain_text() {
        let logins = vec![(
            Role::ChiefOfStaff,
            LoginState::NoConfigDir("missing".into()),
        )];
        let fake = Fake::new(installed(), logins);
        let lines = lines(&World::new(), "local", "/d\u{1b}[31m", &fake);

        assert!(
            lines[1].contains("no config dir \"/d\\u{1b}[31m\"/roles/"),
            "{}",
            lines[1]
        );
    }
}
