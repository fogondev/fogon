//! The clients against the real router on a loopback port: the whole path a remote runtime and
//! the CLI take, and the rules of the client.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

use std::sync::Arc;
use std::time::Duration;

use fogon_core::work::application::{
    AgentOverrides, AuthService, Completion, ControlPlane, ConversationFilter, CreateTicket,
    EmptyPromptSource, OpenConversation, Ports, PostMessage, TokenKind, WorkError,
};
use fogon_core::work::domain::{
    AgentName, AgentProfile, ClaimRequest, CommandPattern, DomainError, EventKind, Guardrails,
    KeyPrefix, Origin, Project, RunEvent, RunId, RunStatus, TicketStatus, WorkspaceName,
};
use fogon_core::work::runtime::RuntimeLink;
use fogon_core::work::testing::{
    FixedClock, InMemoryAuditLog, InMemoryAuthStore, InMemoryWorkStore, SequentialIds,
    StaticAgentTemplates,
};
use fogon_orchestrator_client::{
    ConfigError, RegisterError, RuntimeClient, RuntimeSpec, Timeouts, UrlProblem, UserClient,
};
use fogon_orchestrator_http::{EventHub, OrchestratorApi, Sha256Tokens, TokioWaker};

struct Server {
    url: String,
    admin: String,
    user: String,
    operator: String,
    auth_store: Arc<InMemoryAuthStore>,
    clock: Arc<FixedClock>,
    auth: AuthService,
    plane: ControlPlane,
}

async fn serve() -> Server {
    let clock = Arc::new(FixedClock::new(1_000_000));
    let hub = Arc::new(EventHub::with_epoch("0badcafe"));
    let waker = Arc::new(TokioWaker::default());
    let ids = Arc::new(SequentialIds::default());
    let plane = ControlPlane::new(Ports {
        store: Arc::new(InMemoryWorkStore::default()),
        clock: clock.clone(),
        ids: ids.clone(),
        bus: hub.clone(),
        waker: waker.clone(),
        prompts: Arc::new(EmptyPromptSource),
    })
    .with_templates(Arc::new(StaticAgentTemplates::generic()));
    let auth_store = Arc::new(InMemoryAuthStore::default());
    let auth = AuthService::new(
        auth_store.clone(),
        Arc::new(Sha256Tokens),
        clock.clone(),
        ids,
    );
    let admin = auth
        .issue(TokenKind::Admin, "root", None)
        .await
        .unwrap()
        .secret;
    let user = auth
        .issue(TokenKind::User, "app", None)
        .await
        .unwrap()
        .secret;
    let operator = auth
        .issue(TokenKind::Operator, "operator", None)
        .await
        .unwrap()
        .secret;
    plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    let served = plane.clone();
    let router = OrchestratorApi::new(plane, auth.clone(), waker, hub)
        .with_audit_log(Arc::new(InMemoryAuditLog::default()))
        .with_long_poll_ms(200)
        .router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Server {
        url,
        admin,
        user,
        operator,
        auth_store,
        clock,
        auth,
        plane: served,
    }
}

fn spec(name: &str) -> RuntimeSpec {
    RuntimeSpec {
        name: name.to_owned(),
        labels: vec!["mac".to_owned()],
        providers: vec!["claude-code".to_owned()],
        launchers: vec!["host".to_owned()],
        capacity: 2,
        public_key: None,
    }
}

async fn runtime(s: &Server, name: &str) -> RuntimeClient {
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let registration = admin.create_registration_token("boot", None).await.unwrap();
    let (client, _) = RuntimeClient::register(
        &s.url,
        &registration.token,
        &spec(name),
        Timeouts::default(),
    )
    .await
    .unwrap();
    client
}

fn claim() -> ClaimRequest {
    ClaimRequest {
        runtime: "mac".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }
}

fn say(project: &str, text: &str) -> PostMessage {
    PostMessage {
        project: project.to_owned(),
        ticket: None,
        text: text.to_owned(),
        submission_id: None,
        origin: Origin::Api,
    }
}

fn text(run: &RunId, seq: u64, body: &str) -> RunEvent {
    RunEvent::new(run.clone(), seq, 5, EventKind::Text, body)
}

#[tokio::test]
async fn a_remote_runtime_takes_a_run_from_claim_to_complete() {
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let link = runtime(&s, "mac").await;
    assert!(
        link.claim(&claim()).await.unwrap().is_none(),
        "nothing yet: 204"
    );

    let posted = user
        .post_message(&say("fogon", "do the thing"))
        .await
        .unwrap();
    let task = link.claim(&claim()).await.unwrap().expect("a task");
    assert_eq!(task.run.status, RunStatus::Claimed);
    assert_eq!(task.ticket.key, posted.ticket.key);
    assert_eq!(task.messages[0].text, "do the thing");
    // The ticket and the claim name the agent that runs it (D138).
    let agent = AgentName::new("fogon-agent").unwrap();
    assert_eq!(posted.ticket.agent, Some(agent.clone()));
    assert_eq!(task.ticket.agent, Some(agent.clone()));
    assert_eq!(task.agent, Some(agent));

    let run = link.start(&task.run.id).await.unwrap();
    assert_eq!(run.status, RunStatus::Running);
    let events = [text(&task.run.id, 1, "a"), text(&task.run.id, 2, "b")];
    let ack = link.events(&task.run.id, &events).await.unwrap();
    assert_eq!((ack.acked_seq, ack.cancel), (2, false));
    let gap = link
        .events(&task.run.id, &[text(&task.run.id, 9, "z")])
        .await
        .unwrap_err();
    assert_eq!(
        gap,
        WorkError::Domain(DomainError::SeqGap { expected_seq: 3 })
    );
    let beat = link.heartbeat().await.unwrap();
    assert_eq!(beat.renewed, vec![task.run.id.clone()]);
    let done = link
        .complete(&task.run.id, Completion::succeeded())
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Succeeded);

    let ticket = user.ticket(&posted.ticket.key).await.unwrap();
    assert_ne!(ticket.status, TicketStatus::InProgress);
    assert_eq!(user.runs(&posted.ticket.key).await.unwrap().len(), 1);
    assert_eq!(user.run_events(&task.run.id, 0, 10).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_lost_lease_is_lease_lost_and_the_registry_is_visible() {
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let link = runtime(&s, "mac").await;
    user.post_message(&say("fogon", "go")).await.unwrap();
    let task = link.claim(&claim()).await.unwrap().unwrap();
    link.start(&task.run.id).await.unwrap();
    s.clock.advance(60_001);
    let lost = link.heartbeat().await.unwrap();
    assert_eq!(lost.lost, vec![task.run.id.clone()]);
    let error = link
        .complete(&task.run.id, Completion::succeeded())
        .await
        .unwrap_err();
    assert!(
        matches!(error, WorkError::LeaseLost { ref run } if run == task.run.id.as_str()),
        "{error:?}"
    );
    assert_eq!(user.runtimes().await.unwrap().len(), 1);
    link.deregister().await.unwrap();
    assert_eq!(user.runtimes().await.unwrap().len(), 0);
    assert!(matches!(
        link.heartbeat().await,
        Err(WorkError::Unavailable(_))
    ));
}

#[tokio::test]
async fn the_user_routes_through_the_client() {
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    assert_eq!(user.projects().await.unwrap()[0].name, "fogon");
    let created = user
        .create_ticket(&CreateTicket {
            project: "fogon".to_owned(),
            title: "Fix it".to_owned(),
            description: String::new(),
            origin: Origin::Api,
            send_to_work: false,
        })
        .await
        .unwrap();
    assert_eq!(created.ticket.status, TicketStatus::Backlog);
    let moved = user
        .move_ticket(&created.ticket.key, TicketStatus::Todo)
        .await
        .unwrap();
    assert_eq!(moved.status, TicketStatus::Todo);
    assert_eq!(
        user.tickets("fogon", Some(TicketStatus::Todo), 10)
            .await
            .unwrap()
            .len(),
        1
    );
    let cancelled = user.cancel_ticket(&created.ticket.key).await.unwrap();
    assert_eq!(cancelled.status, TicketStatus::Cancelled);
    assert!(matches!(
        user.move_ticket(&created.ticket.key, TicketStatus::Done)
            .await,
        Err(WorkError::Conflict(_))
    ));
    assert_eq!(user.stats().await.unwrap().len(), 1);
    let empty = user.post_message(&say("fogon", "  ")).await.unwrap_err();
    assert_eq!(empty, WorkError::Domain(DomainError::EmptyMessage));
}

#[tokio::test]
async fn talk_settings_and_the_budget_travel_through_the_client() {
    use fogon_core::work::application::Completion;
    use fogon_core::work::domain::{ClaimRequest, TalkSettings};
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let name = AgentName::new("fogon-agent").unwrap();

    // Created with them, read back, and a bad one is refused by the server.
    let made = admin
        .create_agent(
            &AgentName::new("talker").unwrap(),
            None,
            AgentOverrides {
                talk_settings: Some(TalkSettings {
                    model: Some("sonnet".to_owned()),
                    effort: Some("low".to_owned()),
                    budget_tokens: Some(1_000),
                }),
                ..AgentOverrides::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(made.talk_settings.model.as_deref(), Some("sonnet"));
    assert_eq!(made.talk_settings.budget_tokens, Some(1_000));
    let mut agent = user.agent(&name).await.unwrap();
    agent.talk_settings.effort = Some("extreme".to_owned());
    assert!(admin.edit_agent(&agent).await.is_err());
    agent.talk_settings = TalkSettings {
        budget_tokens: Some(1_000),
        ..TalkSettings::default()
    };
    let edited = admin.edit_agent(&agent).await.unwrap();
    assert_eq!(edited.talk_settings, agent.talk_settings);

    // The conversation shows its budget, and a spent one is refused with the typed error.
    let opened = user
        .open_conversation(&OpenConversation {
            agent: name,
            project: Some("fogon".to_owned()),
            title: None,
        })
        .await
        .unwrap();
    assert_eq!((opened.spent_tokens, opened.budget_tokens), (0, 1_000));
    user.post_conversation_message(&opened.id, "hello")
        .await
        .unwrap();
    let task = s
        .plane
        .claim_once(&ClaimRequest {
            runtime: "rt".to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: Vec::new(),
            talk: true,
        })
        .await
        .unwrap()
        .unwrap();
    s.plane.start(&task.run.id, "rt").await.unwrap();
    let mut done = Completion::succeeded();
    done.outcome.usage.output_tokens = 1_000;
    s.plane.complete(&task.run.id, "rt", done).await.unwrap();
    assert_eq!(
        user.conversation(&opened.id).await.unwrap().spent_tokens,
        1_000
    );
    assert_eq!(
        user.post_conversation_message(&opened.id, "more").await,
        Err(WorkError::Domain(DomainError::BudgetExhausted {
            spent: 1_000,
            budget: 1_000
        }))
    );
}

#[tokio::test]
async fn conversations_go_through_the_client_without_a_ticket() {
    use fogon_core::work::domain::{Author, ConversationStatus};
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let agent = AgentName::new("fogon-agent").unwrap();
    let opened = user
        .open_conversation(&OpenConversation {
            agent: agent.clone(),
            project: Some("fogon".to_owned()),
            title: Some("Pricing".to_owned()),
        })
        .await
        .unwrap();
    assert_eq!(opened.title, "Pricing");
    assert_eq!(opened.status, ConversationStatus::Open);
    let first = user
        .post_conversation_message(&opened.id, "hello")
        .await
        .unwrap();
    assert_eq!((first.seq, first.author), (1, Author::Human));
    user.post_conversation_message(&opened.id, "again")
        .await
        .unwrap();
    let page = user.conversation_messages(&opened.id, 1, 10).await.unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].text, "again");
    let listed = user
        .conversations(
            &ConversationFilter {
                agent: Some(agent),
                project: Some("fogon".to_owned()),
            },
            10,
        )
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, opened.id);
    assert_eq!(user.conversation(&opened.id).await.unwrap().id, opened.id);
    assert_eq!(user.tickets("fogon", None, 10).await.unwrap(), []);
    let closed = user.close_conversation(&opened.id).await.unwrap();
    assert_eq!(closed.status, ConversationStatus::Closed);
    assert!(matches!(
        user.post_conversation_message(&opened.id, "late").await,
        Err(WorkError::Conflict(_))
    ));
    assert_eq!(
        user.post_conversation_message(&opened.id, " ").await,
        Err(WorkError::Domain(DomainError::EmptyMessage)),
        "a closed conversation still says the text is empty first"
    );
}

#[tokio::test]
async fn tokens_are_admin_only_and_a_registration_token_is_single_use() {
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    assert!(matches!(
        user.create_token("x", false).await,
        Err(WorkError::Forbidden(_))
    ));
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let made = admin.create_token("cli", false).await.unwrap();
    let cli = UserClient::new(&s.url, &made.token).unwrap();
    cli.check().await.unwrap();
    admin.revoke_token(&made.id).await.unwrap();
    assert!(cli.check().await.is_err());
    let registration = admin.create_registration_token("boot", None).await.unwrap();
    RuntimeClient::register(&s.url, &registration.token, &spec("a"), Timeouts::default())
        .await
        .unwrap();
    let again =
        RuntimeClient::register(&s.url, &registration.token, &spec("b"), Timeouts::default()).await;
    assert!(matches!(
        again,
        Err(RegisterError::Work(WorkError::Unavailable(_)))
    ));
    let _ = &s.auth;
}

#[tokio::test]
async fn the_event_stream_resumes_with_the_last_id() {
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let mut stream = user.events(None).await.unwrap();
    let hello = stream.next().await.unwrap().unwrap();
    assert_eq!(hello.event, "hello");
    user.post_message(&say("fogon", "one")).await.unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first.event, "ticket.created");
    drop(stream);
    user.post_message(&say("fogon", "two")).await.unwrap();
    let mut resumed = user.events(Some(&first.id)).await.unwrap();
    let next = tokio::time::timeout(Duration::from_secs(3), resumed.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(next.event, "message.added", "what came after the last id");
}

// ---- the rules of the client

#[tokio::test]
async fn a_redirect_is_never_followed_and_a_token_never_shows_in_an_error() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = hits.clone();
    let target = listener.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let counter = counter.clone();
            tokio::spawn(async move {
                let mut buffer = [0u8; 4096];
                let n = socket.read(&mut buffer).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..n]).to_string();
                if text.starts_with("GET /elsewhere") {
                    counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                let reply = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target}/elsewhere\r\nContent-Length: 0\r\n\r\n"
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    let secret = "fgu_supersecrettoken0123456789";
    let client = UserClient::new(&url, secret).unwrap();
    let error = client.projects().await.unwrap_err();
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the redirect was not followed"
    );
    let shown = format!("{error} {error:?} {client:?}");
    assert!(
        !shown.contains(secret) && !format!("{error}").contains("127.0.0.1"),
        "{shown}"
    );
}

#[test]
fn https_is_required_except_for_loopback_and_bad_input_is_rejected_without_echo() {
    for (url, problem) in [
        ("http://example.com", UrlProblem::InsecureScheme),
        ("ftp://example.com", UrlProblem::InsecureScheme),
        ("https://user:pw@example.com", UrlProblem::UserInfo),
        ("https://example.com?x=1", UrlProblem::QueryOrFragment),
        ("nonsense", UrlProblem::NotAnUrl),
    ] {
        assert!(
            matches!(UserClient::new(url, "tok"), Err(ConfigError::InvalidUrl(p)) if p == problem),
            "{url}"
        );
        assert!(
            matches!(
                RuntimeClient::new(url, "tok"),
                Err(ConfigError::InvalidUrl(_))
            ),
            "{url}"
        );
    }
    assert!(UserClient::new("https://orch.example.com", "tok").is_ok());
    assert!(UserClient::new("http://localhost:1", "tok").is_ok());
    assert!(UserClient::new("http://[::1]:1", "tok").is_ok());
    assert!(matches!(
        UserClient::new("https://orch.example.com", "  "),
        Err(ConfigError::InvalidToken)
    ));
    assert!(matches!(
        UserClient::new("https://orch.example.com", "a\nb"),
        Err(ConfigError::InvalidToken)
    ));
}

#[tokio::test]
async fn an_unreachable_server_is_unavailable_and_says_nothing_secret() {
    let client = UserClient::with_timeouts(
        "http://127.0.0.1:1",
        "fgu_topsecret",
        Timeouts {
            connect: Duration::from_millis(300),
            request: Duration::from_millis(300),
            claim: Duration::from_millis(300),
        },
    )
    .unwrap();
    let error = client.projects().await.unwrap_err();
    assert!(matches!(error, WorkError::Unavailable(_)));
    assert!(!format!("{error}").contains("topsecret"));
}

#[tokio::test]
async fn an_admin_removes_a_runtime_and_it_can_no_longer_call() {
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let registration = admin.create_registration_token("boot", None).await.unwrap();
    let (runtime, _) = RuntimeClient::register(
        &s.url,
        &registration.token,
        &spec("gone"),
        Timeouts::default(),
    )
    .await
    .unwrap();
    let listed = admin.runtimes().await.unwrap();
    assert_eq!(listed.len(), 1);
    let user = UserClient::new(&s.url, &s.user).unwrap();
    assert!(user.revoke_runtime(&listed[0].id).await.is_err());
    admin.revoke_runtime(&listed[0].id).await.unwrap();
    assert_eq!(admin.runtimes().await.unwrap().len(), 0);
    assert!(runtime.deregister().await.is_err(), "its token is dead");
    assert!(matches!(
        admin.revoke_runtime("gone").await,
        Err(WorkError::NotFound { .. })
    ));
}

/// What a project carries (the repos, the limits, the model, the effort, the system prompt)
/// survives the HTTP round trip through the client and the real router.
#[tokio::test]
async fn a_project_with_its_repos_and_full_profile_round_trips() {
    let s = serve().await;
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let mut profile = AgentProfile::new("claude-code");
    profile.limits_minutes = Some(30);
    profile.limits_tokens = Some(200_000);
    profile.model = Some("opus".to_owned());
    profile.effort = Some("high".to_owned());
    profile.system_prompt = Some("You are the agent of shop.".to_owned());
    let mut project = Project::new("shop", KeyPrefix::new("SHOP").unwrap(), profile);
    project.repos = vec![fogon_core::work::domain::Repo {
        url: "https://github.com/acme/shop".to_owned(),
        home: true,
    }];
    let applied = user.apply_project(&project).await.unwrap();
    // Applying a project without a default agent gives it its own (T2.1).
    project.default_agent = Some(AgentName::new("shop-agent").unwrap());
    assert_eq!(applied, project);
    let listed = user.projects().await.unwrap();
    assert!(listed.contains(&project), "{listed:?}");
}

#[tokio::test]
async fn a_client_with_a_workspace_uses_its_namespace_and_never_reaches_another() {
    let s = serve().await;
    let acme = WorkspaceName::new("acme").unwrap();
    // The operator creates the workspace (twice is the same one) and sees them all.
    let operator = UserClient::new(&s.url, &s.operator).unwrap();
    assert_eq!(
        operator.create_workspace("acme").await.unwrap().name,
        "acme"
    );
    assert_eq!(
        operator.create_workspace("acme").await.unwrap().name,
        "acme"
    );
    s.auth_store.add_workspace(&acme);
    let names: Vec<String> = operator
        .workspaces()
        .await
        .unwrap()
        .into_iter()
        .map(|w| w.name)
        .collect();
    assert_eq!(names, ["acme", "default"]);
    // It mints an admin for acme through acme's namespace and applies a project there.
    let operator_in_acme = UserClient::new(&s.url, &s.operator)
        .unwrap()
        .with_workspace(acme.clone());
    assert_eq!(operator_in_acme.workspace(), Some(&acme));
    let minted = operator_in_acme.create_token("boss", true).await.unwrap();
    let boss = UserClient::new(&s.url, &minted.token)
        .unwrap()
        .with_workspace(acme.clone());
    let project = Project::new(
        "crew",
        KeyPrefix::new("CREW").unwrap(),
        AgentProfile::new("claude-code"),
    );
    let applied = boss.apply_project(&project).await.unwrap();
    assert_eq!(applied.workspace, acme);
    let made = boss.post_message(&say("crew", "hello")).await.unwrap();
    assert_eq!(made.ticket.key.to_string(), "CREW-1");
    assert_eq!(boss.tickets("crew", None, 10).await.unwrap().len(), 1);
    assert_eq!(
        boss.projects()
            .await
            .unwrap()
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["crew"]
    );
    assert_eq!(boss.workspaces().await.unwrap().len(), 1);
    // Without a workspace the client keeps using the alias: the token's own, as before.
    let alias = UserClient::new(&s.url, &minted.token).unwrap();
    assert_eq!(alias.projects().await.unwrap().len(), 1);
    // A client of default naming acme, and the reverse, meet a wall.
    let outsider = UserClient::new(&s.url, &s.user)
        .unwrap()
        .with_workspace(acme.clone());
    assert!(matches!(
        outsider.projects().await,
        Err(WorkError::NotFound { .. })
    ));
    let key = made.ticket.key;
    assert!(matches!(
        UserClient::new(&s.url, &s.user).unwrap().ticket(&key).await,
        Err(WorkError::NotFound { .. })
    ));
    // And only the operator creates workspaces.
    let member = UserClient::new(&s.url, &s.admin).unwrap();
    assert!(member.create_workspace("mine").await.is_err());
}

#[tokio::test]
async fn agents_round_trip_through_the_client_and_follow_its_workspace() {
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let member = UserClient::new(&s.url, &s.user).unwrap();
    let name = |text: &str| AgentName::new(text).unwrap();

    let templates = member.agent_templates().await.unwrap();
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].name, "generic");

    let made = admin
        .create_agent(&name("reviewer"), None, AgentOverrides::default())
        .await
        .unwrap();
    assert_eq!(made.template.as_deref(), Some("generic"));
    let mut profile = AgentProfile::new("claude-code");
    profile.model = Some("opus".to_owned());
    let overrides = AgentOverrides {
        instructions: Some("Test it.".to_owned()),
        profile: Some(profile),
        ..AgentOverrides::default()
    };
    let tester = admin
        .create_agent(&name("tester"), Some("generic"), overrides)
        .await
        .unwrap();
    assert_eq!(tester.instructions, "Test it.");
    assert_eq!(tester.profile.model.as_deref(), Some("opus"));
    assert!(matches!(
        admin
            .create_agent(&name("x"), Some("nope"), AgentOverrides::default())
            .await,
        Err(WorkError::NotFound { .. })
    ));
    assert!(matches!(
        admin
            .create_agent(&name("reviewer"), None, AgentOverrides::default())
            .await,
        Err(WorkError::Conflict(_))
    ));

    // A member reads and cannot write.
    let listed: Vec<String> = member
        .agents()
        .await
        .unwrap()
        .iter()
        .map(|agent| agent.name.to_string())
        .collect();
    assert_eq!(listed, ["fogon-agent", "reviewer", "tester"]);
    assert_eq!(
        member.agent(&name("tester")).await.unwrap().name,
        name("tester")
    );
    assert!(
        member
            .create_agent(&name("other"), None, AgentOverrides::default())
            .await
            .is_err()
    );

    // An edit changes the agent and keeps its template.
    let mut edited = tester.clone();
    edited.instructions = "Review only.".to_owned();
    edited.template = Some("something-else".to_owned());
    let edited = admin.edit_agent(&edited).await.unwrap();
    assert_eq!(edited.instructions, "Review only.");
    assert_eq!(edited.template.as_deref(), Some("generic"));

    // Assign, default, unassign, reassign a ticket, delete.
    admin
        .assign_agent("fogon", &name("reviewer"))
        .await
        .unwrap();
    let assigned: Vec<String> = member
        .project_agents("fogon")
        .await
        .unwrap()
        .iter()
        .map(|agent| agent.name.to_string())
        .collect();
    assert_eq!(assigned, ["fogon-agent", "reviewer"]);
    let project = admin
        .set_default_agent("fogon", &name("tester"))
        .await
        .unwrap();
    assert_eq!(project.default_agent, Some(name("tester")));
    assert!(matches!(
        admin.unassign_agent("fogon", &name("tester")).await,
        Err(WorkError::Conflict(_))
    ));
    admin
        .unassign_agent("fogon", &name("fogon-agent"))
        .await
        .unwrap();
    let ticket = admin
        .create_ticket(&CreateTicket {
            project: "fogon".to_owned(),
            title: "work".to_owned(),
            description: String::new(),
            origin: Origin::Cli,
            send_to_work: false,
        })
        .await
        .unwrap()
        .ticket;
    let given = admin
        .reassign_ticket(&ticket.key, &name("reviewer"))
        .await
        .unwrap();
    assert_eq!(given.agent, Some(name("reviewer")));
    assert!(matches!(
        admin.delete_agent(&name("tester")).await,
        Err(WorkError::Conflict(_))
    ));
    admin.delete_agent(&name("fogon-agent")).await.unwrap();
    assert!(matches!(
        member.agent(&name("fogon-agent")).await,
        Err(WorkError::NotFound { .. })
    ));

    // The workspace of the client names the routes: acme has none of default's agents.
    let acme = WorkspaceName::new("acme").unwrap();
    let operator = UserClient::new(&s.url, &s.operator).unwrap();
    operator.create_workspace("acme").await.unwrap();
    s.auth_store.add_workspace(&acme);
    let in_acme = operator.with_workspace(acme);
    assert_eq!(in_acme.agents().await.unwrap().len(), 0);
    assert!(matches!(
        in_acme.agent(&name("reviewer")).await,
        Err(WorkError::NotFound { .. })
    ));
}

#[tokio::test]
async fn the_audit_trail_reads_through_the_client_for_an_admin_only() {
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let member = UserClient::new(&s.url, &s.user).unwrap();
    admin
        .create_agent(
            &AgentName::new("reviewer").unwrap(),
            None,
            AgentOverrides::default(),
        )
        .await
        .unwrap();
    assert!(
        member
            .create_agent(
                &AgentName::new("sneaky").unwrap(),
                None,
                AgentOverrides::default()
            )
            .await
            .is_err()
    );
    let entries = admin.audit(None).await.unwrap();
    let seen: Vec<_> = entries
        .iter()
        .map(|e| {
            (
                e.actor_label.as_str(),
                e.action.as_str(),
                e.outcome.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("app", "agent.create", "refused"),
            ("root", "agent.create", "ok")
        ]
    );
    assert_eq!(admin.audit(Some(1)).await.unwrap().len(), 1);
    assert!(member.audit(None).await.is_err());
}

#[tokio::test]
async fn a_forbidden_action_is_forbidden_and_a_refused_token_is_not() {
    let s = serve().await;
    let member = UserClient::new(&s.url, &s.user).unwrap();
    // 403: the token is good, the role is not enough.
    assert!(matches!(
        member
            .create_agent(
                &AgentName::new("sneaky").unwrap(),
                None,
                AgentOverrides::default()
            )
            .await,
        Err(WorkError::Forbidden(_))
    ));
    // 401: the token itself is refused; that stays a credential/availability problem.
    let stranger = UserClient::new(&s.url, "not-a-token").unwrap();
    let refused = stranger.check().await;
    assert!(
        matches!(refused, Err(WorkError::Unavailable(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn an_agent_with_provider_model_and_effort_is_one_create_request() {
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let made = admin
        .create_agent(
            &AgentName::new("tuned").unwrap(),
            None,
            AgentOverrides {
                provider: Some("claude-code".to_owned()),
                model: Some("opus".to_owned()),
                effort: Some("high".to_owned()),
                ..AgentOverrides::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(made.profile.model.as_deref(), Some("opus"));
    assert_eq!(made.profile.effort.as_deref(), Some("high"));
    assert_eq!(made.profile.provider, "claude-code");
    let actions: Vec<String> = admin
        .audit(None)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.action)
        .collect();
    assert_eq!(actions, ["agent.create"]);
}

fn denying(text: &str) -> Guardrails {
    let mut g = Guardrails::default();
    g.commands.deny = vec![CommandPattern::new(text).unwrap()];
    g
}

#[tokio::test]
async fn guardrails_travel_through_the_client_and_reach_the_claimed_task() {
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let name = |text: &str| AgentName::new(text).unwrap();

    // Created with them, read back, edited, and a bad one is refused by the server.
    let made = admin
        .create_agent(
            &name("careful"),
            None,
            AgentOverrides {
                guardrails: Some(denying("rm -rf")),
                ..AgentOverrides::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(made.guardrails, denying("rm -rf"));
    let mut edited = made.clone();
    edited.guardrails = denying("npm publish");
    assert_eq!(
        admin.edit_agent(&edited).await.unwrap().guardrails,
        denying("npm publish")
    );
    assert_eq!(
        user.agent(&name("careful")).await.unwrap().guardrails,
        denying("npm publish")
    );
    let mut bad = edited.clone();
    bad.guardrails.limits.minutes = Some(0);
    let error = admin.edit_agent(&bad).await.unwrap_err().to_string();
    assert!(error.contains("guardrails.limits.minutes"), "{error}");

    // The project's layer and the agent's reach the runtime in the claimed task.
    let mut project = user.projects().await.unwrap().remove(0);
    project.guardrails = denying("git push --force");
    project.guardrails.limits.minutes = Some(20);
    admin.apply_project(&project).await.unwrap();
    admin
        .set_default_agent("fogon", &name("careful"))
        .await
        .unwrap();
    let link = runtime(&s, "mac").await;
    user.post_message(&say("fogon", "go")).await.unwrap();
    let task = link.claim(&claim()).await.unwrap().expect("a task");
    let denied: Vec<&str> = task
        .guardrails
        .commands
        .deny
        .iter()
        .map(CommandPattern::as_str)
        .collect();
    assert_eq!(denied, ["git push --force", "npm publish"]);
    assert_eq!(task.guardrails.limits.minutes, Some(20));
    assert_eq!(task.run.max_minutes, 20);
}

#[tokio::test]
async fn the_sandbox_image_travels_through_the_client_and_reaches_the_claimed_task() {
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let name = AgentName::new("gpu").unwrap();
    let made = admin
        .create_agent(
            &name,
            None,
            AgentOverrides {
                sandbox_image: Some("fogon-sandbox:gpu".to_owned()),
                ..AgentOverrides::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(made.sandbox_image.as_deref(), Some("fogon-sandbox:gpu"));
    let mut edited = made.clone();
    edited.sandbox_image = Some("team/img:2".to_owned());
    assert_eq!(
        admin
            .edit_agent(&edited)
            .await
            .unwrap()
            .sandbox_image
            .as_deref(),
        Some("team/img:2")
    );
    let mut bad = edited.clone();
    bad.sandbox_image = Some("two words".to_owned());
    let error = admin.edit_agent(&bad).await.unwrap_err().to_string();
    assert!(error.contains("sandbox.image"), "{error}");
    assert_eq!(
        user.agent(&name).await.unwrap().sandbox_image.as_deref(),
        Some("team/img:2")
    );

    admin.set_default_agent("fogon", &name).await.unwrap();
    let link = runtime(&s, "mac").await;
    user.post_message(&say("fogon", "go")).await.unwrap();
    let task = link.claim(&claim()).await.unwrap().expect("a task");
    assert_eq!(task.sandbox_image.as_deref(), Some("team/img:2"));
}

#[tokio::test]
async fn mcp_servers_travel_through_the_client_and_reach_the_claimed_task() {
    use fogon_core::work::domain::{McpServer, McpTransport, SecretName};
    let s = serve().await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let user = UserClient::new(&s.url, &s.user).unwrap();
    let name = AgentName::new("dev").unwrap();
    let acme = McpServer {
        name: "acme".to_owned(),
        transport: McpTransport::Stdio {
            command: "npx".to_owned(),
            args: vec!["-y".to_owned()],
            install: Some("npm i -g acme".to_owned()),
        },
        secrets: vec![SecretName::new("ACME_TOKEN").unwrap()],
        tools: vec!["search".to_owned()],
    };
    let made = admin
        .create_agent(
            &name,
            None,
            AgentOverrides {
                mcp_servers: Some(vec![acme.clone()]),
                ..AgentOverrides::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(made.mcp_servers, vec![acme.clone()]);
    let mut bad = made.clone();
    bad.mcp_servers[0].name = "fogon".to_owned();
    let error = admin.edit_agent(&bad).await.unwrap_err().to_string();
    assert!(error.contains("`fogon`"), "{error}");
    assert_eq!(
        user.agent(&name).await.unwrap().mcp_servers,
        vec![acme.clone()]
    );

    admin.set_default_agent("fogon", &name).await.unwrap();
    let link = runtime(&s, "mac").await;
    user.post_message(&say("fogon", "go")).await.unwrap();
    let task = link.claim(&claim()).await.unwrap().expect("a task");
    assert_eq!(task.mcp_servers, vec![acme]);
}
