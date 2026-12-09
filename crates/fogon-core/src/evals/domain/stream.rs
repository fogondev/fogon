//! The live count of a provider's stream (FOGO-59 E4): what one line says, and the meter that adds
//! it up. The agent shares the container's user and can write lines into the stream, so the meter
//! only ever goes up (CISO N20).

use std::collections::BTreeMap;

use super::UsageEntry;
use crate::metrics::domain::TokenCounts;

/// The most tokens one invocation may spend, both sides and every repeat (all four counters, cache
/// reads included). A constant: raising it is a human decision (ADR 0011; D86 raised it from 5M so
/// that one experiment, every case on both sides three times, fits one invocation).
pub const EVAL_TOKEN_CAP: u64 = 50_000_000;
/// What a run is planned at when its case has no `budget.tokens`: twice what a real run spent
/// (about 195,000 tokens, D86).
pub const DEFAULT_CASE_BUDGET: u64 = 400_000;
/// The longest stream line parsed; a longer one kills the container (CISO N23).
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
/// The most the run root may hold while a turn runs (CISO N14).
pub const MAX_RUN_ROOT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The longest message id the meter keeps; a usage line with a longer one counts as unparsed
/// (CISO S2). Claude's ids are `msg_` plus about 24 characters.
pub const MAX_MESSAGE_ID_BYTES: usize = 128;
/// The most distinct message ids one turn may have; past it the container is killed (CISO S2).
pub const MAX_MESSAGE_IDS: usize = 100_000;
/// The longest `limits.timeout_seconds` a case may ask for (CISO S5). A constant, like the cap.
pub const EVAL_MAX_TIMEOUT_SECONDS: u64 = 3_600;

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
    /// The sum of every message's total, kept up to date by `feed`.
    live: u64,
    result_total: u64,
    unparsed: u32,
    too_many_ids: bool,
}

impl TurnMeter {
    /// An empty meter for a provider (the name usage is recorded under).
    #[must_use]
    pub fn new(provider: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            messages: BTreeMap::new(),
            live: 0,
            result_total: 0,
            unparsed: 0,
            too_many_ids: false,
        }
    }

    /// Whether the stream used more distinct message ids than [`MAX_MESSAGE_IDS`]: it is forged or
    /// broken, and the turn must stop.
    #[must_use]
    pub fn too_many_ids(&self) -> bool {
        self.too_many_ids
    }

    /// Counts an event. A message id repeated counts once, at the highest value seen for each
    /// counter, so nothing the stream says can lower the total.
    pub fn feed(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Usage { id, .. } if id.len() > MAX_MESSAGE_ID_BYTES => {
                self.unparsed_line();
            }
            StreamEvent::Usage { id, model, tokens } => {
                if self.messages.len() >= MAX_MESSAGE_IDS && !self.messages.contains_key(&id) {
                    self.too_many_ids = true;
                    return;
                }
                let entry = self
                    .messages
                    .entry(id)
                    .or_insert((model, TokenCounts::default()));
                let seen = &mut entry.1;
                let before = seen.total().unwrap_or(u64::MAX);
                seen.input = seen.input.max(tokens.input);
                seen.output = seen.output.max(tokens.output);
                seen.cache_read = seen.cache_read.max(tokens.cache_read);
                seen.cache_write = seen.cache_write.max(tokens.cache_write);
                // Kept as a running sum: the total is read on every stream line, and a turn may
                // have up to `MAX_MESSAGE_IDS` messages.
                let after = seen.total().unwrap_or(u64::MAX);
                self.live = self.live.saturating_add(after.saturating_sub(before));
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
        self.live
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
    fn an_overlong_id_is_unparsed_and_adds_nothing() {
        let mut meter = TurnMeter::new("claude");
        meter.feed(usage(&"m".repeat(MAX_MESSAGE_ID_BYTES + 1), 10, 10));
        assert_eq!((meter.total(), meter.unparsed()), (0, 1));
        meter.feed(usage(&"m".repeat(MAX_MESSAGE_ID_BYTES), 10, 10));
        assert_eq!(meter.total(), 20);
    }

    #[test]
    fn the_id_set_is_bounded() {
        let mut meter = TurnMeter::new("claude");
        for n in 0..MAX_MESSAGE_IDS {
            meter.feed(usage(&format!("id{n}"), 0, 0));
        }
        assert!(!meter.too_many_ids());
        // A known id still counts; a new one past the bound is refused.
        meter.feed(usage("id0", 1, 1));
        assert!(!meter.too_many_ids());
        meter.feed(usage("one-more", 1, 1));
        assert!(meter.too_many_ids());
        assert_eq!(meter.total(), 2);
    }

    #[test]
    fn unparsed_lines_are_counted() {
        let mut meter = TurnMeter::new("claude");
        meter.unparsed_line();
        meter.unparsed_line();
        assert_eq!(meter.unparsed(), 2);
    }
}
