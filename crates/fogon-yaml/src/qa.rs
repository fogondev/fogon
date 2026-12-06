//! QA scenario files, parsed with the strict settings of `factory.yaml` and no aliases at all.

use fogon_core::qa::application::ScenarioParser;
use fogon_core::qa::domain::Scenario;

/// Parses a scenario file (schema version 1) into the core model.
///
/// A scenario is attacker-shaped text: unknown keys, aliases, merge keys, tags and more than one
/// document are refused, and the message holds key names (quoted) but never a value.
#[derive(Debug, Clone, Copy, Default)]
pub struct YamlScenarioParser;

impl ScenarioParser for YamlScenarioParser {
    fn parse_scenario(&self, text: &str) -> Result<Scenario, String> {
        let mut options = super::options();
        if let Some(budget) = options.budget.as_mut() {
            budget.max_aliases = 0;
        }
        options.alias_limits.max_total_replayed_events = 0;
        serde_saphyr::from_str_with_options(text, options)
            .map_err(|error| super::errors::describe(error.without_snippet()))
    }
}
