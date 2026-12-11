//! The brigade view (part C6): `GET /v1/brigade` and `GET /v1/brigade/{agent}`, read-only (D59).
//!
//! Permissions and the provider settings are computed by the code `fogon permissions install`
//! runs, never read from the agents' home. Memory is Brasa's database, opened read-only per
//! request; its text was written by agents and is escaped and cut here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use brasa_core::domain::{ProfileId, SpaceId, Tier, is_hidden};
use brasa_sqlite::{EntryRow, SqliteStore};
use fogon_claude_code::FsPermissionsInstaller;
use fogon_core::factory::application::{
    BrigadePack, MEMORY_PROFILE, MachinePaths, install_inputs, station_config,
};
use fogon_core::factory::domain::{Agent, Factory, Level};
use fogon_core::shared::domain::format_rfc3339;
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::{Value, json};

use crate::swap::Swap;

/// Most memory entries listed for a station.
const MAX_ENTRIES: usize = 200;
/// Most characters of a memory title, body, agent and task.
const MAX_TITLE: usize = 80;
const MAX_BODY: usize = 2000;
const MAX_AGENT: usize = 64;
const MAX_TASK: usize = 32;
/// The most a request waits for the memory database.
const MEMORY_DEADLINE: Duration = Duration::from_secs(2);

/// The brigade of the factory loaded at start, and where Brasa's database is.
pub(crate) struct Brigade {
    factory: Swap<Factory>,
    memory: PathBuf,
}

/// Why a station cannot be shown.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StationError {
    /// No agent of that name in the factory.
    NotFound,
    /// Install would refuse this brigade; the message is install's.
    Refused(String),
    /// The embedded pack or the render failed.
    Internal,
}

impl Brigade {
    pub(crate) fn new(factory: Arc<Factory>, memory: PathBuf) -> Self {
        Self {
            factory: Swap::new(factory),
            memory,
        }
    }

    /// The brigade of the factory after it was reloaded.
    pub(crate) fn reload(&self, factory: Arc<Factory>) {
        self.factory.set(factory);
    }

    /// `GET /v1/brigade`.
    pub(crate) fn stations(&self) -> Result<Value, StationError> {
        let factory = self.factory.get();
        let stations = factory
            .agents()
            .iter()
            .map(station)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({ "stations": stations }))
    }

    /// `GET /v1/brigade/{agent}`.
    pub(crate) async fn detail(&self, name: &str) -> Result<Value, StationError> {
        let factory = self.factory.get();
        let agent = factory
            .agents()
            .iter()
            .find(|agent| agent.name.as_str() == name)
            .ok_or(StationError::NotFound)?;
        let options = install_inputs(&factory, MachinePaths::placeholders(), None)
            .map_err(|error| StationError::Refused(error.to_string()))?;
        let config = station_config(
            &EmbeddedBrigadePack,
            &FsPermissionsInstaller,
            &options,
            agent.role,
        )
        .map_err(|_| StationError::Internal)?;
        let mut provider_config: Value =
            serde_json::from_str(&config.settings).map_err(|_| StationError::Internal)?;
        if let Some(object) = provider_config.as_object_mut() {
            object.remove("env");
        }
        let recipe = EmbeddedBrigadePack
            .role(agent.role)
            .map_err(|_| StationError::Internal)?
            .instructions;
        // Memory is the project's (harness v2, S2): every agent of the install shows the same.
        let project = options.mcp.as_ref().map_or("", |mcp| mcp.project.as_str());
        let (memory, memory_status) = read_memory(&self.memory, project).await;
        let mut body = station(agent)?;
        let extra = json!({
            "personality": {
                "autonomy": level(agent.autonomy),
                "verbosity": level(agent.verbosity),
                "strictness": Value::Null,
            },
            "memory": memory,
            "memory_status": memory_status,
            "recipe": recipe,
            "permissions": config.rules.iter().map(|rule| json!({
                "rule": rule.rule,
                "source": rule.source.id(),
            })).collect::<Vec<_>>(),
            "skills": [],
            "subagents": [],
            "provider_config": provider_config,
        });
        if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
            body.extend(extra);
        }
        Ok(body)
    }
}

fn level(level: Level) -> &'static str {
    level.id()
}

/// The station of an agent: who it is, from the factory and the role's `ROLE.md`.
fn station(agent: &Agent) -> Result<Value, StationError> {
    let description = EmbeddedBrigadePack
        .role(agent.role)
        .map_err(|_| StationError::Internal)?
        .description;
    Ok(json!({
        "name": agent.name.as_str(),
        "display_name": agent.display_name,
        "role": agent.role.id(),
        "provider": agent.provider.id(),
        "runtime": agent.runtime.as_str(),
        "tagline": (!description.is_empty()).then_some(description),
    }))
}

/// The project's semantic entries, then its episodic ones, newest first, and how the read went. The
/// database is never created or changed; a failure is one line on stderr naming the path.
async fn read_memory(path: &Path, project: &str) -> (Vec<Value>, &'static str) {
    if matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    {
        return (Vec::new(), "missing");
    }
    if let Ok(Ok(found)) = tokio::time::timeout(MEMORY_DEADLINE, entries(path, project)).await {
        return (found, "available");
    }
    let _ = std::io::Write::write_all(
        &mut std::io::stderr(),
        format!("fogond: memory {}: unreadable\n", path.display()).as_bytes(),
    );
    (Vec::new(), "unreadable")
}

async fn entries(path: &Path, project: &str) -> Result<Vec<Value>, ()> {
    let space = SpaceId::new(project).map_err(|_| ())?;
    let profile = ProfileId::new(MEMORY_PROFILE).map_err(|_| ())?;
    let store = SqliteStore::open_read_only(path).await.map_err(|_| ())?;
    let mut found = Vec::new();
    for tier in [Tier::Semantic, Tier::Episodic] {
        let room = MAX_ENTRIES - found.len();
        let rows = store
            .recent_entries((&space, &profile), tier, room, (MAX_BODY, MAX_AGENT))
            .await
            .map_err(|_| ())?;
        found.extend(rows.iter().map(|row| item(row, tier)));
    }
    store.close().await;
    Ok(found)
}

/// One memory item of the contract: agent-written text, escaped and cut.
fn item(row: &EntryRow, tier: Tier) -> Value {
    let title_line = row.text.split(['\n', '\r']).next().unwrap_or_default();
    json!({
        "ref": row.id,
        "tier": tier.as_str(),
        "title": escape(title_line, false, MAX_TITLE),
        "body": escape(&row.text, true, MAX_BODY),
        "agent": row.agent.as_deref().map(|agent| escape(agent, false, MAX_AGENT)),
        "task": row.task.as_deref().map(|task| escape(task, false, MAX_TASK)),
        "date": format_rfc3339(row.created_at.saturating_mul(1000)),
    })
}

/// Hidden and control characters become `<U+XXXX>` (a line break stays when `keep_newlines`, and
/// otherwise a line break or a tab is a space); then at most `max` characters are kept.
fn escape(text: &str, keep_newlines: bool, max: usize) -> String {
    text.chars()
        .map(|c| match c {
            '\n' if keep_newlines => "\n".to_owned(),
            '\n' | '\t' | '\u{2028}' | '\u{2029}' => " ".to_owned(),
            c if c.is_control() || is_hidden(c) => format!("<U+{:04X}>", u32::from(c)),
            c => c.to_string(),
        })
        .collect::<String>()
        .chars()
        .take(max)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn hidden_characters_are_shown_and_text_is_cut_by_characters() {
        assert_eq!(escape("a\u{202E}b", false, 80), "a<U+202E>b");
        assert_eq!(escape("a\nb\tc", false, 80), "a b c");
        assert_eq!(escape("a\nb\u{7}", true, 80), "a\nb<U+0007>");
        assert_eq!(escape("ñññññ", false, 3), "ñññ");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod view_tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use brasa_core::application::ports::MemoryStore;
    use brasa_core::domain::{AgentId, NewEntry, Provenance, TaskId, Timestamp};
    use fogon_core::factory::application::{Environment, load_factory};
    use fogon_core::factory::domain::Role;
    use fogon_yaml::YamlFactoryFile;

    use super::*;

    struct Env;

    impl Environment for Env {
        fn var(&self, _: &str) -> Option<String> {
            Some("a-value".to_owned())
        }
    }

    const FACTORY: &str = "orchestrator:
  type: multica
  url: https://multica.example.invalid
  token: ${MULTICA_API_TOKEN}
  workspace: w
providers: [claude-code]
runtimes:
  - name: local
    type: host
stack_commands: [cargo, make]
agents:
  - name: arch
    role: architect
    provider: claude-code
    runtime: local
  - name: dev
    role: developer
    provider: claude-code
    runtime: local
    personality: only for the agent
  - name: ops
    role: devops
    provider: claude-code
    runtime: local
projects:
  - name: demo
    integration_gate: devops
    repos:
      - url: https://github.com/example/demo
        home: true
    team: [arch, dev, ops]
";

    fn brigade(factory: &str, memory: &Path, dir: &Path) -> Brigade {
        let file = dir.join("factory.yaml");
        std::fs::write(&file, factory).unwrap();
        let factory = load_factory(&YamlFactoryFile::new(&file), &Env).unwrap();
        Brigade::new(Arc::new(factory), memory.to_path_buf())
    }

    /// An entry of the project `project`: memory is the project's, whoever wrote it.
    fn entry(project: &str, tier: Tier, text: &str, at: i64) -> NewEntry {
        NewEntry {
            space: SpaceId::new(project).unwrap(),
            profile: ProfileId::new(MEMORY_PROFILE).unwrap(),
            tier,
            text: text.to_owned(),
            provenance: Provenance {
                agent: Some(AgentId::new("arch").unwrap()),
                task: Some(TaskId::new("T-1").unwrap()),
                tainted: false,
            },
            evidence: Vec::new(),
            supersedes: Vec::new(),
            created_at: Timestamp::from_unix(at),
            valid_until: None,
        }
    }

    async fn seed(path: &Path) {
        let store = SqliteStore::open(path).await.unwrap();
        let hidden = format!("t \u{202E}x\n{}", "y".repeat(3000));
        for new in [
            entry("demo", Tier::Semantic, "old", 100),
            entry("demo", Tier::Semantic, "new", 200),
            entry("demo", Tier::Episodic, &hidden, 150),
            entry("demo", Tier::Working, "note", 300),
            entry("another-project", Tier::Semantic, "other", 400),
        ] {
            store.insert(new).await.unwrap();
        }
        store.close().await;
    }

    fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|f| {
                let f = f.unwrap();
                (
                    f.file_name().to_string_lossy().into_owned(),
                    std::fs::read(f.path()).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn stations_come_in_file_order_with_the_roles_tagline() {
        let tmp = tempfile::tempdir().unwrap();
        let body = brigade(FACTORY, &tmp.path().join("m.db"), tmp.path())
            .stations()
            .unwrap();
        let stations = body["stations"].as_array().unwrap();
        assert_eq!(stations[0]["name"], "arch");
        assert_eq!(stations[0]["role"], "architect");
        assert_eq!(stations[1]["display_name"], Value::Null);
        let doc = EmbeddedBrigadePack.role(Role::Architect).unwrap();
        assert_eq!(stations[0]["tagline"], doc.description.as_str());
    }

    #[tokio::test]
    async fn the_detail_has_rules_sources_recipe_and_no_environment_or_prompt_text() {
        let tmp = tempfile::tempdir().unwrap();
        let view = brigade(FACTORY, &tmp.path().join("none.db"), tmp.path());
        let body = view.detail("dev").await.unwrap();
        let text = body.to_string();
        assert!(!text.contains("GIT_CONFIG") && !text.contains("only for the agent"));
        assert!(body["provider_config"].get("env").is_none());
        assert!(text.contains("<agents-home>/.fogon"));
        let rules = body["permissions"].as_array().unwrap();
        for program in ["cargo", "make"] {
            let rule = json!({"rule": format!("command: {program}"), "source": "stack_commands"});
            assert!(rules.contains(&rule), "{program}");
        }
        assert_eq!(
            body["personality"],
            json!({"autonomy": "medium", "verbosity": "medium", "strictness": null})
        );
        assert_eq!(body["skills"], json!([]));
        let doc = EmbeddedBrigadePack.role(Role::Developer).unwrap();
        assert_eq!(body["recipe"], doc.instructions.as_str());
        assert_eq!(body["memory_status"], "missing");
        assert!(!tmp.path().join("none.db").exists());
    }

    #[tokio::test]
    async fn memory_is_listed_by_tier_newest_first_escaped_cut_and_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.db");
        seed(&path).await;
        let before = files(dir.path());
        let view = brigade(FACTORY, &path, tmp.path());
        let body = view.detail("arch").await.unwrap();
        assert_eq!(body["memory_status"], "available");
        let memory = body["memory"].as_array().unwrap();
        let titles: Vec<&str> = memory
            .iter()
            .map(|m| m["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["new", "old", "t <U+202E>x"]);
        assert_eq!(memory[0]["date"], "1970-01-01T00:03:20Z");
        assert_eq!(
            (memory[0]["agent"].as_str(), memory[0]["task"].as_str()),
            (Some("arch"), Some("T-1"))
        );
        assert_eq!(memory[2]["tier"], "episodic");
        assert_eq!(memory[2]["body"].as_str().unwrap().chars().count(), 2000);
        assert_eq!(files(dir.path()), before);
    }

    #[tokio::test]
    async fn an_unreadable_memory_is_reported_not_failed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.db");
        seed(&path).await;
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[60..64].copy_from_slice(&99_u32.to_be_bytes());
        std::fs::write(&path, bytes).unwrap();
        let body = brigade(FACTORY, &path, tmp.path())
            .detail("arch")
            .await
            .unwrap();
        assert_eq!(body["memory_status"], "unreadable");
        assert_eq!(body["memory"], json!([]));
    }

    #[tokio::test]
    async fn an_unknown_agent_is_not_found_and_a_shared_role_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let view = brigade(FACTORY, &tmp.path().join("m.db"), tmp.path());
        assert_eq!(
            view.detail("nobody").await.unwrap_err(),
            StationError::NotFound
        );
        let shared = FACTORY
            .replace(
                "  - name: dev\n",
                "  - name: dev2\n    role: developer\n    provider: claude-code\n    runtime: local\n  - name: dev\n",
            )
            .replace("team: [arch, dev, ops]", "team: [arch, dev, ops, dev2]");
        let view = brigade(&shared, &tmp.path().join("m.db"), tmp.path());
        let refused = view.detail("dev").await;
        assert!(
            matches!(&refused, Err(StationError::Refused(m)) if m.contains("role developer has 2 agents")),
            "{refused:?}"
        );
        assert!(view.stations().is_ok());
    }
}
