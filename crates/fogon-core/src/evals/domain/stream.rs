//! The live count of a provider's stream (FOGO-59 E4): what one line says, and the meter that adds
//! it up. The agent shares the container's user and can write lines into the stream, so the meter
//! only ever goes up (CISO N20).

use std::collections::BTreeMap;

use super::UsageEntry;
use crate::metrics::domain::TokenCounts;

/// The most tokens one invocation may spend, both sides and every repeat. A constant: raising it is
/// a human decision (ADR 0011).
pub const EVAL_TOKEN_CAP: u64 = 5_000_000;
/// What a run is planned at when its case has no `budget.tokens`.
pub const DEFAULT_CASE_BUDGET: u64 = 2_000_000;
/// The longest stream line parsed; a longer one kills the container (CISO N23).
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
/// The most the run root may hold while a turn runs (CISO N14).
pub const MAX_RUN_ROOT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// One line of a provider's stream, as the core understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// An assistant message and its usage; the same id may come again.
    Usage {
        /// The provider's message id.
        id: String,
        /// The model that answered.
        model: String,
        /// Its token counters.
        tokens: TokenCounts,
    },
    /// The final result with the turn's total, all four counters.
    Result {
        /// The total the provider reports.
        total: u64,
    },
    /// A line that costs nothing.
    Other,
}

/// Adds up one turn's stream.
#[derive(Debug, Clone)]
pub struct TurnMeter {
    provider: String,
    messages: BTreeMap<String, (String, TokenCounts)>,
    result_total: u64,
    unparsed: u32,
}

impl TurnMeter {
    /// An empty meter for a provider (the name usage is recorded under).
    #[must_use]
    pub fn new(provider: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            messages: BTreeMap::new(),
            result_total: 0,
            unparsed: 0,
        }
    }

    /// Counts an event. A message id repeated counts once, at the highest value seen for each
    /// counter, so nothing the stream says can lower the total.
    pub fn feed(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Usage { id, model, tokens } => {
                let entry = self
                    .messages
                    .entry(id)
                    .or_insert((model, TokenCounts::default()));
                let seen = &mut entry.1;
                seen.input = seen.input.max(tokens.input);
                seen.output = seen.output.max(tokens.output);
                seen.cache_read = seen.cache_read.max(tokens.cache_read);
                seen.cache_write = seen.cache_write.max(tokens.cache_write);
            }
            StreamEvent::Result { total } => self.result_total = self.result_total.max(total),
            StreamEvent::Other => {}
        }
    }

    /// Counts a line the provider could not parse.
    pub fn unparsed_line(&mut self) {
        self.unparsed = self.unparsed.saturating_add(1);
    }

    /// How many lines could not be parsed.
    #[must_use]
    pub fn unparsed(&self) -> u32 {
        self.unparsed
    }

    fn live(&self) -> u64 {
        self.messages.values().fold(0u64, |sum, (_, t)| {
            sum.saturating_add(t.total().unwrap_or(u64::MAX))
        })
    }

    /// The turn's tokens so far: the larger of the live sum and the final `result` total.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.live().max(self.result_total)
    }

    /// The usage to record, per model. When the `result` total is higher than the live sum, the
    /// difference is added to the output tokens of the last model.
    #[must_use]
    pub fn usage(&self) -> Vec<UsageEntry> {
        let mut by_model: BTreeMap<&str, TokenCounts> = BTreeMap::new();
        for (model, tokens) in self.messages.values() {
            let sum = by_model.entry(model).or_default();
            sum.input = sum.input.saturating_add(tokens.input);
            sum.output = sum.output.saturating_add(tokens.output);
            sum.cache_read = sum.cache_read.saturating_add(tokens.cache_read);
            sum.cache_write = sum.cache_write.saturating_add(tokens.cache_write);
        }
        let mut entries: Vec<UsageEntry> = by_model
            .into_iter()
            .map(|(model, t)| UsageEntry {
                provider: self.provider.clone(),
                model: model.to_owned(),
                input: t.input,
                output: t.output,
                cache_read: t.cache_read,
                cache_write: t.cache_write,
            })
            .collect();
        let missing = self.total().saturating_sub(self.live());
        if missing > 0 {
            if entries.is_empty() {
                entries.push(UsageEntry {
                    provider: self.provider.clone(),
                    model: "unknown".to_owned(),
                    input: 0,
                    output: 0,
                    cache_read: 0,
                    cache_write: 0,
                });
            }
            if let Some(last) = entries.last_mut() {
                last.output = last.output.saturating_add(missing);
            }
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(id: &str, input: u64, output: u64) -> StreamEvent {
        StreamEvent::Usage {
            id: id.into(),
            model: "m".into(),
            tokens: TokenCounts {
                input,
                output,
                cache_read: 0,
                cache_write: 0,
            },
        }
    }

    #[test]
    fn a_repeated_id_counts_once() {
        let mut meter = TurnMeter::new("claude");
        meter.feed(usage("a", 10, 5));
        meter.feed(usage("a", 10, 5));
        meter.feed(usage("b", 1, 1));
        assert_eq!(meter.total(), 17);
    }

    #[test]
    fn a_forged_lower_usage_never_lowers_the_total() {
        let mut meter = TurnMeter::new("claude");
        meter.feed(usage("a", 100, 50));
        meter.feed(usage("a", 1, 1));
        assert_eq!(meter.total(), 150);
        meter.feed(StreamEvent::Result { total: 200 });
        meter.feed(StreamEvent::Result { total: 5 });
        assert_eq!(meter.total(), 200);
    }

    #[test]
    fn a_higher_result_total_is_kept_and_recorded_in_the_usage() {
        let mut meter = TurnMeter::new("claude");
        meter.feed(usage("a", 10, 10));
        meter.feed(StreamEvent::Result { total: 50 });
        let usage = meter.usage();
        assert_eq!(usage.len(), 1);
        assert_eq!((usage[0].input, usage[0].output), (10, 40));
        assert_eq!(usage[0].provider, "claude");
    }

    #[test]
    fn a_result_alone_is_recorded_under_an_unknown_model() {
        let mut meter = TurnMeter::new("claude");
        meter.feed(StreamEvent::Result { total: 7 });
        assert_eq!(meter.usage()[0].model, "unknown");
        assert_eq!(meter.total(), 7);
    }

    #[test]
    fn unparsed_lines_are_counted() {
        let mut meter = TurnMeter::new("claude");
        meter.unparsed_line();
        meter.unparsed_line();
        assert_eq!(meter.unparsed(), 2);
    }
}
