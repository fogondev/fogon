//! The token rules through the public use cases, over the in-memory stores.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::application::{Completion, PostMessage, WorkError};
use crate::work::domain::{
    AgentProfile, ClaimRequest, DEFAULT_WORKSPACE, KeyPrefix, Origin, Project, RunStatus,
    TicketStatus, WorkspaceName,
};
use crate::work::testing::{AuthHarness, block_on};

fn spec(name: &str) -> RegisterRuntime {
    RegisterRuntime {
        public_key: None,
        name: name.to_owned(),
        labels: vec!["mac".to_owned()],
        providers: vec!["claude-code".to_owned()],
        launchers: vec!["host".to_owned()],
        capacity: 2,
    }
}

fn registered(h: &AuthHarness, name: &str) -> Registered {
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    block_on(h.auth.register(&reg.secret, &spec(name))).expect("register")
}

#[test]
fn a_secret_is_shown_once_and_only_its_hash_is_stored() {
    let h = AuthHarness::new();
    let issued = block_on(h.auth.issue(TokenKind::User, "app", None)).expect("issue");
    let stored = h.store.tokens();
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0].hash, issued.secret);
    assert!(!format!("{stored:?}{issued:?}").contains(&issued.secret));
    assert_eq!(
        block_on(h.auth.authenticate(&issued.secret)).expect("auth"),
        Principal::User {
            token: issued.record.id,
            label: "app".into(),
            workspace: WorkspaceName::default(),
        }
    );
}

#[test]
fn an_unknown_or_revoked_token_is_refused() {
    let h = AuthHarness::new();
    assert_eq!(
        block_on(h.auth.authenticate("made-up")),
        Err(AuthError::Unauthorized)
    );
    let admin = block_on(h.auth.issue(TokenKind::Admin, "root", None)).expect("issue");
    assert!(block_on(h.auth.authenticate(&admin.secret)).is_ok());
    block_on(h.auth.revoke(&admin.record.id)).expect("revoke");
    assert_eq!(
        block_on(h.auth.authenticate(&admin.secret)),
        Err(AuthError::Unauthorized)
    );
    assert!(matches!(
        block_on(h.auth.revoke("ghost")),
        Err(AuthError::Work(WorkError::NotFound { .. }))
    ));
}

#[test]
fn a_registration_token_registers_once_and_expires() {
    let h = AuthHarness::new();
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    let done = block_on(h.auth.register(&reg.secret, &spec("mac"))).expect("register");
    assert_eq!(done.runtime.name, "mac");
    assert_eq!(
        block_on(h.auth.register(&reg.secret, &spec("other"))),
        Err(AuthError::Unauthorized),
        "single use"
    );
    let late = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(1_000))).expect("issue");
    h.clock.advance(1_000);
    assert_eq!(
        block_on(h.auth.register(&late.secret, &spec("late"))),
        Err(AuthError::Unauthorized),
        "expired"
    );
}

#[test]
fn only_a_registration_token_can_register_and_a_bad_request_spends_nothing() {
    let h = AuthHarness::new();
    let user = block_on(h.auth.issue(TokenKind::User, "app", None)).expect("issue");
    assert_eq!(
        block_on(h.auth.register(&user.secret, &spec("mac"))),
        Err(AuthError::Unauthorized)
    );
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    let mut bad = spec("mac");
    bad.capacity = 0;
    assert!(matches!(
        block_on(h.auth.register(&reg.secret, &bad)),
        Err(AuthError::Invalid(_))
    ));
    assert!(block_on(h.auth.register(&reg.secret, &spec("mac"))).is_ok());
}

#[test]
fn a_runtime_name_is_unique_among_registered_runtimes() {
    let h = AuthHarness::new();
    registered(&h, "mac");
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    assert!(matches!(
        block_on(h.auth.register(&reg.secret, &spec("mac"))),
        Err(AuthError::Work(WorkError::Conflict(_)))
    ));
    assert!(
        block_on(h.auth.register(&reg.secret, &spec("other"))).is_ok(),
        "the refused request left the token usable"
    );
}

#[test]
fn a_runtime_token_is_the_runtimes_and_only_reaches_the_runtime_routes() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    let principal = block_on(h.auth.authenticate(&done.token.secret)).expect("auth");
    assert_eq!(
        principal,
        Principal::Runtime {
            token: done.token.record.id.clone(),
            label: done.token.record.label.clone(),
            runtime_id: done.runtime.id.clone(),
            name: "mac".to_owned(),
            workspace: WorkspaceName::default(),
        }
    );
    assert_eq!(authorize(&principal, Access::Runtime), Ok(()));
    for access in [Access::User, Access::Admin, Access::Registration] {
        assert_eq!(authorize(&principal, access), Err(AuthError::Forbidden));
    }
}

fn ws(name: &str) -> WorkspaceName {
    WorkspaceName::new(name).expect("workspace name")
}

fn principal_of(role: &str, workspace: &str) -> Principal {
    match role {
        "operator" => Principal::Operator {
            token: "o".into(),
            label: "op".into(),
        },
        "admin" => Principal::Admin {
            token: "a".into(),
            label: "ad".into(),
            workspace: ws(workspace),
        },
        "user" => Principal::User {
            token: "u".into(),
            label: "us".into(),
            workspace: ws(workspace),
        },
        "runtime" => Principal::Runtime {
            token: "t".into(),
            label: "rt".into(),
            runtime_id: "r".into(),
            name: "mac".into(),
            workspace: ws(workspace),
        },
        _ => Principal::Registration {
            token: "g".into(),
            label: "rg".into(),
            workspace: ws(workspace),
        },
    }
}

/// The whole role by workspace matrix (D140): every principal of workspace `alpha` against a
/// route of each kind in `alpha` and in `beta`. The operator has no workspace and reaches the
/// admin and user routes of any; nobody else crosses.
#[test]
fn the_role_by_workspace_matrix() {
    use Access::{Admin, Registration, Runtime, User};
    // (role, access, allowed in its own workspace, allowed in another)
    let matrix = [
        ("operator", Admin, true, true),
        ("operator", User, true, true),
        ("operator", Runtime, false, false),
        ("operator", Registration, false, false),
        ("admin", Admin, true, false),
        ("admin", User, true, false),
        ("admin", Runtime, false, false),
        ("admin", Registration, false, false),
        ("user", Admin, false, false),
        ("user", User, true, false),
        ("user", Runtime, false, false),
        ("user", Registration, false, false),
        ("runtime", Admin, false, false),
        ("runtime", User, false, false),
        ("runtime", Runtime, true, false),
        ("runtime", Registration, false, false),
        ("registration", Admin, false, false),
        ("registration", User, false, false),
        ("registration", Runtime, false, false),
        ("registration", Registration, true, false),
    ];
    for (role, access, same, other) in matrix {
        let principal = principal_of(role, "alpha");
        for (workspace, allowed) in [("alpha", same), ("beta", other)] {
            let expected = if allowed {
                Ok(())
            } else {
                Err(AuthError::Forbidden)
            };
            assert_eq!(
                authorize_in(&principal, access, &ws(workspace)),
                expected,
                "{role} on a {access:?} route of {workspace}"
            );
        }
    }
}

#[test]
fn only_the_operator_has_no_workspace_and_the_kind_only_check_is_unchanged() {
    assert_eq!(principal_of("operator", "x").workspace(), None);
    for role in ["admin", "user", "runtime", "registration"] {
        assert_eq!(
            principal_of(role, "alpha").workspace(),
            Some(&ws("alpha")),
            "{role}"
        );
    }
    let admin = principal_of("admin", "default");
    let user = principal_of("user", "default");
    assert_eq!(authorize(&admin, Access::User), Ok(()));
    assert_eq!(authorize(&admin, Access::Admin), Ok(()));
    assert_eq!(authorize(&user, Access::Admin), Err(AuthError::Forbidden));
    assert_eq!(authorize(&user, Access::Runtime), Err(AuthError::Forbidden));
    assert_eq!(
        authorize(&admin, Access::Runtime),
        Err(AuthError::Forbidden)
    );
    assert_eq!(
        authorize(&principal_of("operator", "x"), Access::Admin),
        Ok(())
    );
}

#[test]
fn a_token_records_its_workspace_and_the_default_path_is_unchanged() {
    let h = AuthHarness::new();
    h.store.add_workspace(&ws("alpha"));
    // `issue` is the pre-workspace call: it lands in `default`.
    let plain = block_on(h.auth.issue(TokenKind::Admin, "root", None)).expect("issue");
    assert_eq!(plain.record.workspace, Some(WorkspaceName::default()));
    assert_eq!(
        block_on(h.auth.authenticate(&plain.secret)).expect("auth"),
        Principal::Admin {
            token: plain.record.id.clone(),
            label: "root".into(),
            workspace: WorkspaceName::default()
        }
    );
    let alpha = ws("alpha");
    let admin = block_on(
        h.auth
            .issue_in(TokenKind::Admin, Some(&alpha), "alpha admin", None),
    )
    .expect("a");
    let member = block_on(
        h.auth
            .issue_in(TokenKind::User, Some(&alpha), "alpha app", None),
    )
    .expect("u");
    assert_eq!(admin.record.workspace.as_ref(), Some(&alpha));
    assert_eq!(admin.record.label, "alpha admin", "the label is kept");
    assert_eq!(
        block_on(h.auth.authenticate(&admin.secret)).expect("auth"),
        Principal::Admin {
            token: admin.record.id,
            label: "alpha admin".into(),
            workspace: alpha.clone()
        }
    );
    assert_eq!(
        block_on(h.auth.authenticate(&member.secret)).expect("auth"),
        Principal::User {
            token: member.record.id,
            label: "alpha app".into(),
            workspace: alpha
        }
    );
}

#[test]
fn an_operator_token_has_no_workspace_and_is_never_issued_with_one() {
    let h = AuthHarness::new();
    let operator = block_on(h.auth.issue_in(TokenKind::Operator, None, "boot", None)).expect("op");
    assert_eq!(operator.record.workspace, None);
    assert_eq!(operator.record.kind.as_str(), "operator");
    assert_eq!(
        block_on(h.auth.authenticate(&operator.secret)).expect("auth"),
        Principal::Operator {
            token: operator.record.id,
            label: "boot".into(),
        }
    );
    // `issue` without a workspace for the operator kind is the same token.
    let plain = block_on(h.auth.issue(TokenKind::Operator, "again", None)).expect("issue");
    assert_eq!(plain.record.workspace, None);
    let default = WorkspaceName::default();
    assert!(matches!(
        block_on(
            h.auth
                .issue_in(TokenKind::Operator, Some(&default), "x", None)
        ),
        Err(AuthError::Invalid(_))
    ));
}

#[test]
fn a_token_of_a_workspace_that_does_not_exist_is_refused() {
    let h = AuthHarness::new();
    let ghost = ws("ghost");
    for kind in [TokenKind::Admin, TokenKind::User, TokenKind::Registration] {
        assert!(
            matches!(
                block_on(h.auth.issue_in(kind, Some(&ghost), "x", Some(1_000))),
                Err(AuthError::Work(WorkError::NotFound {
                    kind: "workspace",
                    ..
                }))
            ),
            "{kind:?}"
        );
    }
    assert!(h.store.tokens().is_empty());
    assert!(matches!(
        block_on(h.auth.issue_in(TokenKind::Admin, None, "x", None)),
        Err(AuthError::Invalid(_))
    ));
    assert!(matches!(
        block_on(
            h.auth
                .issue_in(TokenKind::Runtime, Some(&ws("default")), "x", None)
        ),
        Err(AuthError::Invalid(_))
    ));
}

#[test]
fn a_runtime_belongs_to_the_workspace_of_its_registration_token() {
    let h = AuthHarness::new();
    let alpha = ws("alpha");
    h.store.add_workspace(&alpha);
    let reg =
        block_on(
            h.auth
                .issue_in(TokenKind::Registration, Some(&alpha), "boot", Some(60_000)),
        )
        .expect("issue");
    assert_eq!(
        block_on(h.auth.authenticate(&reg.secret)).expect("auth"),
        Principal::Registration {
            token: reg.record.id.clone(),
            label: "boot".into(),
            workspace: alpha.clone()
        }
    );
    let done = block_on(h.auth.register(&reg.secret, &spec("mac"))).expect("register");
    assert_eq!(done.runtime.workspace, alpha);
    assert_eq!(done.token.record.workspace.as_ref(), Some(&alpha));
    assert_eq!(done.token.record.label, "mac");
    let principal = block_on(h.auth.authenticate(&done.token.secret)).expect("auth");
    assert_eq!(principal.workspace(), Some(&alpha));
    assert_eq!(
        block_on(h.auth.runtimes()).expect("list")[0]
            .runtime
            .workspace,
        alpha
    );
    // The default path: a registration token from `issue` registers into `default`.
    let plain = registered(&h, "other");
    assert_eq!(plain.runtime.workspace, WorkspaceName::default());
}

#[test]
fn revoking_by_a_workspace_principal_never_reaches_another_workspace() {
    let h = AuthHarness::new();
    let alpha = ws("alpha");
    h.store.add_workspace(&alpha);
    let mine = block_on(
        h.auth
            .issue_in(TokenKind::Admin, Some(&alpha), "mine", None),
    )
    .expect("a");
    let theirs = block_on(h.auth.issue(TokenKind::User, "theirs", None)).expect("d");
    let operator = block_on(h.auth.issue(TokenKind::Operator, "op", None)).expect("o");
    let actor = block_on(h.auth.authenticate(&mine.secret)).expect("auth");
    assert!(matches!(
        block_on(h.auth.revoke_as(&actor, &theirs.record.id)),
        Err(AuthError::Work(WorkError::NotFound { kind: "token", .. }))
    ));
    assert!(block_on(h.auth.authenticate(&theirs.secret)).is_ok());
    assert!(matches!(
        block_on(h.auth.revoke_as(&actor, &operator.record.id)),
        Err(AuthError::Work(WorkError::NotFound { .. }))
    ));
    block_on(h.auth.revoke_as(&actor, &mine.record.id)).expect("own workspace");
    let boss = block_on(h.auth.authenticate(&operator.secret)).expect("auth");
    block_on(h.auth.revoke_as(&boss, &theirs.record.id)).expect("the operator reaches any");
    assert_eq!(
        block_on(h.auth.authenticate(&theirs.secret)),
        Err(AuthError::Unauthorized)
    );
}

#[test]
fn removing_a_runtime_by_a_workspace_principal_never_reaches_another_workspace() {
    let h = AuthHarness::new();
    let alpha = ws("alpha");
    h.store.add_workspace(&alpha);
    let done = registered(&h, "mac");
    let admin = block_on(
        h.auth
            .issue_in(TokenKind::Admin, Some(&alpha), "mine", None),
    )
    .expect("a");
    let actor = block_on(h.auth.authenticate(&admin.secret)).expect("auth");
    assert!(matches!(
        block_on(h.auth.revoke_runtime_as(&actor, &h.work.plane, "mac")),
        Err(AuthError::Work(WorkError::NotFound {
            kind: "runtime",
            ..
        }))
    ));
    assert!(block_on(h.auth.authenticate(&done.token.secret)).is_ok());
    let operator = block_on(h.auth.issue(TokenKind::Operator, "op", None)).expect("o");
    let boss = block_on(h.auth.authenticate(&operator.secret)).expect("auth");
    block_on(h.auth.revoke_runtime_as(&boss, &h.work.plane, "mac")).expect("operator");
    assert_eq!(
        block_on(h.auth.authenticate(&done.token.secret)),
        Err(AuthError::Unauthorized)
    );
}

#[test]
fn a_runtime_only_claims_the_runs_of_its_own_workspace() {
    let h = AuthHarness::new();
    let alpha = ws("alpha");
    h.store.add_workspace(&alpha);
    block_on(h.work.plane.create_workspace(alpha.clone())).expect("workspace");
    block_on(
        h.work.plane.apply_project(
            Project::new(
                "elsewhere",
                KeyPrefix::new("ELSE").expect("prefix"),
                AgentProfile::new("claude-code"),
            )
            .in_workspace(alpha.clone()),
        ),
    )
    .expect("project");
    block_on(h.work.plane.post_message(PostMessage {
        project: "elsewhere".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let request = ClaimRequest {
        runtime: "mac".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    };
    let default = WorkspaceName::new(DEFAULT_WORKSPACE).expect("default");
    assert!(
        block_on(h.work.plane.claim_in(&default, &request))
            .expect("claim")
            .is_none(),
        "a runtime of default never gets a run of alpha"
    );
    assert!(
        block_on(h.work.plane.claim_once(&request))
            .expect("claim")
            .is_none(),
        "claim_once is the default workspace's"
    );
    assert!(
        block_on(h.work.plane.claim_in(&alpha, &request))
            .expect("claim")
            .is_some()
    );
}

#[test]
fn deregistering_revokes_the_token_and_requeues_the_claimed_runs() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    block_on(h.work.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(h.work.plane.claim_once(&ClaimRequest {
        runtime: "mac".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    block_on(h.auth.deregister(&h.work.plane, &done.runtime.id)).expect("deregister");
    assert_eq!(
        block_on(h.auth.authenticate(&done.token.secret)),
        Err(AuthError::Unauthorized)
    );
    assert!(block_on(h.auth.runtimes()).expect("list").is_empty());
    let run = block_on(h.work.plane.run(&task.run.id)).expect("run");
    assert_eq!(run.status, RunStatus::Queued, "back in the queue");
    assert_eq!(run.attempt, 2);
    assert!(
        block_on(
            h.work
                .plane
                .complete(&run.id, "mac", Completion::succeeded())
        )
        .is_err()
    );
}

#[test]
fn deregistering_a_running_run_loses_it_and_blocks_the_ticket() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    let posted = block_on(h.work.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "hello".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let task = block_on(h.work.plane.claim_once(&ClaimRequest {
        runtime: "mac".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }))
    .expect("claim")
    .expect("task");
    block_on(h.work.plane.start(&task.run.id, "mac")).expect("start");
    block_on(h.auth.deregister(&h.work.plane, &done.runtime.id)).expect("deregister");
    let run = block_on(h.work.plane.run(&task.run.id)).expect("run");
    assert_eq!(run.status, RunStatus::Lost);
    let ticket = block_on(h.work.plane.ticket(&posted.ticket.key)).expect("ticket");
    assert_eq!(ticket.status, TicketStatus::Blocked);
}

#[test]
fn the_registry_says_who_is_online() {
    let h = AuthHarness::new();
    let done = registered(&h, "mac");
    assert!(block_on(h.auth.runtimes()).expect("list")[0].online);
    h.clock.advance(ONLINE_WINDOW_MS + 1);
    assert!(!block_on(h.auth.runtimes()).expect("list")[0].online);
    block_on(h.auth.seen(&done.runtime.id)).expect("seen");
    assert!(block_on(h.auth.runtimes()).expect("list")[0].online);
}

#[test]
fn the_registration_request_is_validated() {
    let mut ok = spec("mac-mini.1");
    assert!(ok.validate().is_ok());
    for change in [
        |s: &mut RegisterRuntime| s.name = String::new(),
        |s: &mut RegisterRuntime| s.name = "has space".to_owned(),
        |s: &mut RegisterRuntime| s.providers.clear(),
        |s: &mut RegisterRuntime| s.capacity = 65,
        |s: &mut RegisterRuntime| s.labels = vec![String::new()],
    ] {
        change(&mut ok);
        assert!(matches!(ok.validate(), Err(AuthError::Invalid(_))));
        ok = spec("mac-mini.1");
    }
}

#[test]
fn revoking_and_listing_within_a_workspace_stays_in_it() {
    let h = AuthHarness::new();
    let alpha = ws("alpha");
    h.store.add_workspace(&alpha);
    let mine = block_on(h.auth.issue_in(TokenKind::User, Some(&alpha), "mine", None)).expect("a");
    let theirs = block_on(h.auth.issue(TokenKind::User, "theirs", None)).expect("d");
    // The operator names the workspace it works in: a token of another one is not there.
    assert!(matches!(
        block_on(h.auth.revoke_in(&alpha, &theirs.record.id)),
        Err(AuthError::Work(WorkError::NotFound { kind: "token", .. }))
    ));
    block_on(h.auth.revoke_in(&alpha, &mine.record.id)).expect("own workspace");
    assert!(block_on(h.auth.authenticate(&theirs.secret)).is_ok());

    let plane = &h.work.plane;
    registered(&h, "plain");
    let listed = |workspace: &WorkspaceName| {
        block_on(h.auth.runtimes_in(workspace))
            .expect("list")
            .into_iter()
            .map(|view| view.runtime.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(&WorkspaceName::default()), ["plain"]);
    assert!(listed(&alpha).is_empty());
    assert!(matches!(
        block_on(h.auth.revoke_runtime_in(&alpha, plane, "plain")),
        Err(AuthError::Work(WorkError::NotFound {
            kind: "runtime",
            ..
        }))
    ));
    block_on(
        h.auth
            .revoke_runtime_in(&WorkspaceName::default(), plane, "plain"),
    )
    .expect("own workspace");
}

#[test]
fn a_runtime_registers_with_a_public_key_and_can_replace_it_but_only_with_a_key() {
    let h = AuthHarness::new();
    let key = format!("age1{}", "q".repeat(58));
    let other = format!("age1{}", "p".repeat(58));
    let reg = block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    let mut request = spec("mac");
    request.public_key = Some(key.clone());
    let done = block_on(h.auth.register(&reg.secret, &request)).expect("register");
    assert_eq!(done.runtime.public_key.as_deref(), Some(key.as_str()));

    block_on(h.auth.set_runtime_key(&done.runtime.id, &other)).expect("replace");
    let seen = block_on(h.auth.seen(&done.runtime.id)).expect("seen");
    assert_eq!(seen.public_key.as_deref(), Some(other.as_str()));

    for bad in ["", "age1short", "AGE-SECRET-KEY-1QQQ", &key.to_uppercase()] {
        assert!(
            matches!(
                block_on(h.auth.set_runtime_key(&done.runtime.id, bad)),
                Err(AuthError::Invalid(_))
            ),
            "{bad:?} is not a public key"
        );
    }
    assert_eq!(
        block_on(h.auth.set_runtime_key("nobody", &key)),
        Err(AuthError::Unauthorized)
    );
    // A registration with a bad key is refused before the one-time token is spent.
    let again =
        block_on(h.auth.issue(TokenKind::Registration, "boot", Some(60_000))).expect("issue");
    let mut bad = spec("vps");
    bad.public_key = Some("not-a-key".to_owned());
    assert!(matches!(
        block_on(h.auth.register(&again.secret, &bad)),
        Err(AuthError::Invalid(_))
    ));
    assert!(block_on(h.auth.register(&again.secret, &spec("vps"))).is_ok());
}
