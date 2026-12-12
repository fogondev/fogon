//! Workspaces through the use cases and the wire (D148): the use cases over the in-memory store,
//! and the project shape that older peers still send without a workspace.

use super::wire::*;
use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn team() -> WorkspaceName {
    WorkspaceName::new("team").expect("name")
}

fn project(name: &str, prefix: &str) -> Project {
    Project::new(
        name,
        KeyPrefix::new(prefix).expect("prefix"),
        AgentProfile::new("claude-code"),
    )
}

#[test]
fn a_workspace_is_created_once_and_listed_with_the_default_first_by_name() {
    let harness = Harness::new();
    let created = block_on(harness.plane.create_workspace(team())).expect("create");
    assert_eq!(created, Workspace::new(team(), 1_000_000));
    harness.clock.advance(4_000);
    let again = block_on(harness.plane.create_workspace(team())).expect("again");
    assert_eq!(again, created, "creating one that exists changes nothing");
    let all = block_on(harness.plane.workspaces()).expect("list");
    assert_eq!(
        all.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(),
        ["default", "team"]
    );
}

#[test]
fn applying_a_project_to_a_workspace_that_does_not_exist_is_refused() {
    let harness = Harness::new();
    let lost = project("lost", "LOST").in_workspace(team());
    assert!(matches!(
        block_on(harness.plane.apply_project(lost.clone())),
        Err(WorkError::NotFound {
            kind: "workspace",
            ..
        })
    ));
    assert!(
        block_on(harness.plane.projects())
            .expect("projects")
            .iter()
            .all(|p| p.name != "lost")
    );
    block_on(harness.plane.create_workspace(team())).expect("create");
    block_on(harness.plane.apply_project(lost.clone())).expect("now it exists");
    let projects = block_on(harness.plane.projects()).expect("projects");
    let stored = projects.iter().find(|p| p.name == "lost").expect("stored");
    assert_eq!(stored.workspace, team());
    assert_eq!(stored.key_prefix, lost.key_prefix);
}

#[test]
fn a_project_applied_without_a_workspace_lands_in_default() {
    let harness = Harness::new();
    let projects = block_on(harness.plane.projects()).expect("projects");
    assert_eq!(
        projects
            .iter()
            .map(|p| p.workspace.as_str())
            .collect::<Vec<_>>(),
        ["default"]
    );
}

#[test]
fn the_project_wire_shape_carries_the_workspace_and_defaults_it_when_absent() {
    let in_team = project("fogon", "FOGO").in_workspace(team());
    let json = serde_json::to_value(ProjectDto::from(&in_team)).expect("json");
    assert_eq!(json["workspace"], "team");
    let back: ProjectDto = serde_json::from_value(json).expect("dto");
    assert_eq!(Project::try_from(back).expect("domain"), in_team);

    // An older peer sends no workspace: the project is in `default`.
    let old = r#"{"name":"fogon","key_prefix":"FOGO","max_concurrent_runs":1,
        "profile":{"provider":"claude-code","retry_lost":false}}"#;
    let dto: ProjectDto = serde_json::from_str(old).expect("old shape");
    let project = Project::try_from(dto).expect("domain");
    assert_eq!(project.workspace, WorkspaceName::default());

    // The contract declares the field (1.1): it is always sent, `default` included, and a peer
    // that does not know it ignores it.
    let default = ProjectDto::from(&project);
    assert_eq!(default.workspace, "default");
    let json = serde_json::to_value(&default).expect("json");
    assert_eq!(json["workspace"], "default");
    assert_eq!(
        Project::try_from(serde_json::from_value::<ProjectDto>(json).expect("dto"))
            .expect("domain"),
        project
    );

    let mut bad = ProjectDto::from(&in_team);
    bad.workspace = "Not Valid".to_owned();
    assert!(matches!(
        Project::try_from(bad),
        Err(DomainError::Invalid(_))
    ));
}

fn post(harness: &Harness, project: &str) -> Posted {
    block_on(harness.plane.post_message(PostMessage {
        project: project.to_owned(),
        ticket: None,
        text: "work".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post")
}

#[test]
fn what_belongs_to_another_workspace_answers_as_if_it_did_not_exist() {
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("create");
    block_on(
        harness
            .plane
            .apply_project(project("crew", "CREW").in_workspace(team())),
    )
    .expect("apply");
    let own = post(&harness, "crew");
    let default = WorkspaceName::default();
    let run = own.run.expect("a run").id;
    let key = own.ticket.key;

    assert!(block_on(harness.plane.project_in(&team(), "crew")).is_ok());
    assert!(block_on(harness.plane.ticket_in(&team(), &key)).is_ok());
    assert!(block_on(harness.plane.run_in(&team(), &run)).is_ok());
    assert!(matches!(
        block_on(harness.plane.project_in(&default, "crew")),
        Err(WorkError::NotFound {
            kind: "project",
            ..
        })
    ));
    assert!(matches!(
        block_on(harness.plane.ticket_in(&default, &key)),
        Err(WorkError::NotFound { kind: "ticket", .. })
    ));
    assert!(matches!(
        block_on(harness.plane.run_in(&default, &run)),
        Err(WorkError::NotFound { kind: "run", .. })
    ));
    assert_eq!(
        block_on(harness.plane.workspace_of_ticket(&key)).expect("ws"),
        Some(team())
    );
    assert_eq!(
        block_on(harness.plane.workspace_of_run(&run)).expect("ws"),
        Some(team())
    );
}

#[test]
fn lists_and_stats_are_of_one_workspace() {
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("create");
    block_on(
        harness
            .plane
            .apply_project(project("crew", "CREW").in_workspace(team())),
    )
    .expect("apply");
    let default_name = block_on(harness.plane.projects())
        .expect("projects")
        .iter()
        .find(|p| p.workspace == WorkspaceName::default())
        .map(|p| p.name.clone())
        .expect("a project of default");
    post(&harness, "crew");
    post(&harness, &default_name);
    let names = |projects: Vec<Project>| projects.into_iter().map(|p| p.name).collect::<Vec<_>>();
    assert_eq!(
        names(block_on(harness.plane.projects_in(&team())).expect("projects")),
        ["crew"]
    );
    let stats = block_on(harness.plane.stats_in(&team())).expect("stats");
    assert_eq!(
        stats.iter().map(|s| s.project.as_str()).collect::<Vec<_>>(),
        ["crew"]
    );
    assert_eq!(block_on(harness.plane.stats()).expect("stats").len(), 2);
}
