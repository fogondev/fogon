//! The projects the daemon's readers see: the join lives in `fogon-core` (the CLI's install uses
//! it too); this adds what only the daemon needs from it.

use std::collections::HashMap;
use std::sync::Arc;

pub(crate) use fogon_core::factory::application::ProjectsView;
use fogon_core::pass::domain::github_repo;

use crate::pass::{Judged, PassSetup};
use crate::swap::Swap;

/// What the pass needs: each project's repositories on GitHub as `owner/name`, and what judges
/// its pull requests.
pub(crate) fn pass_setup_of(view: &ProjectsView) -> PassSetup {
    let repos: HashMap<String, Vec<String>> = view
        .projects
        .iter()
        .map(|project| {
            let repos = project
                .repos
                .iter()
                .filter_map(|(url, _)| github_repo(url))
                .collect();
            (project.name.as_str().to_owned(), repos)
        })
        .collect();
    let judged: HashMap<String, Judged> = view
        .projects
        .iter()
        .map(|project| {
            let judged = Judged {
                base: project.base_branch.clone(),
                done_criteria: project.done_criteria.clone(),
            };
            (project.name.as_str().to_owned(), judged)
        })
        .collect();
    PassSetup {
        repos: Swap::new(Arc::new(repos)),
        judged: Swap::new(Arc::new(judged)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod tests {
    use fogon_core::factory::application::{
        Environment, FactorySource, FactorySourceError, load_factory,
    };
    use fogon_core::factory::domain::FactoryDraft;
    use fogon_core::work::domain::{AgentName, AgentProfile, KeyPrefix, Repo};
    use fogon_yaml::parse_factory;

    use super::*;
    use fogon_core::factory::domain::Factory;
    use fogon_core::work::domain::Project;

    const FACTORY: &str = "orchestrator:
  mode: local
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
    model: opus
projects:
  - name: demo
    agent_profile: frontier
    done_criteria: [tests pass]
    repos:
      - url: https://github.com/example/demo
        home: true
";

    struct Draft(FactoryDraft);

    impl FactorySource for Draft {
        fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
            Ok(self.0.clone())
        }
    }

    struct NoEnv;

    impl Environment for NoEnv {
        fn var(&self, _: &str) -> Option<String> {
            None
        }
    }

    fn factory() -> Factory {
        let draft = parse_factory("factory.yaml", FACTORY).unwrap();
        load_factory(&Draft(draft), &NoEnv).unwrap()
    }

    fn held(name: &str, prefix: &str, repo: &str) -> Project {
        let mut project = Project::new(
            name,
            KeyPrefix::new(prefix).unwrap(),
            AgentProfile::new("claude-code"),
        );
        project.repos = vec![Repo {
            url: repo.to_owned(),
            home: true,
        }];
        project
    }

    #[test]
    fn the_orchestrator_decides_which_projects_there_are_and_the_files_keep_their_facts() {
        let mut shop = held("shop", "SHOP", "https://github.com/example/shop");
        shop.default_agent = Some(AgentName::new("cashier").unwrap());
        shop.profile.model = Some("sonnet".to_owned());
        // `demo` is listed in the file but the orchestrator holds it with another repo.
        let demo = held("demo", "DEMO", "https://github.com/example/moved");
        // The orchestrator lists `shop` first; the file's projects keep their place.
        let view = ProjectsView::of_orchestrator(&[shop, demo], &factory());
        let names: Vec<&str> = view.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["demo", "shop"]);
        let (demo, shop) = (&view.projects[0], &view.projects[1]);
        assert_eq!(demo.home_repo(), "https://github.com/example/moved");
        assert_eq!(demo.done_criteria, ["tests pass"]);
        assert_eq!(demo.profile.as_deref(), Some("frontier"));
        assert_eq!(demo.agent, "demo");
        // A project no file lists: the default base branch, no done criteria, its own agent.
        assert_eq!(
            (
                shop.base_branch.as_str(),
                shop.done_criteria.len(),
                shop.profile.clone()
            ),
            ("develop", 0, None)
        );
        assert_eq!(
            (shop.agent.as_str(), shop.model.as_deref()),
            ("cashier", Some("sonnet"))
        );
    }

    #[test]
    fn a_project_the_orchestrator_does_not_hold_is_not_there() {
        let view = ProjectsView::of_orchestrator(&[], &factory());
        assert_eq!(view.projects.len(), 0);
        let seeded = ProjectsView::of_factory(&factory());
        assert_eq!(
            seeded.chat_roster(),
            [("demo".to_owned(), Some("demo".to_owned()))]
        );
    }

    #[test]
    fn the_pass_and_the_stations_are_built_from_the_view() {
        let shop = held("shop", "SHOP", "https://github.com/example/shop");
        let view = ProjectsView::of_orchestrator(&[shop], &factory());
        let setup = pass_setup_of(&view);
        assert_eq!(
            setup.repos_of("shop"),
            Some(vec!["example/shop".to_owned()])
        );
        assert_eq!(setup.judged_of("shop").unwrap().base, "develop");
        let stations = view.stations();
        assert_eq!(stations.len(), 1);
        assert_eq!(stations[0].repos, ["https://github.com/example/shop"]);
    }
}
