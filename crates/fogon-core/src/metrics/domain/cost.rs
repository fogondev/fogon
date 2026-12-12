//! Estimated cost of token usage: a price table, billing per provider, integer arithmetic.
//!
//! Prices are micro-USD per million tokens, so `tokens × price` is micro-USD × 10^6: the sums
//! are kept in that unit and divided only to be shown. No floating point.

use std::collections::BTreeMap;

use super::{ModelId, ProviderName, TokenCounts, UsageLine};
use crate::factory::domain::{Billing, Factory, Price, Provider, parse_micro_usd};

const MILLION: u128 = 1_000_000;

/// Default list prices, USD per million tokens, as `(model, input, output, cache_read,
/// cache_write)`. Model ids are as the provider reports them.
///
/// Source: <https://www.anthropic.com/pricing> (API pricing), read on 2026-12-06. `cache_write`
/// is the 5-minute cache write rate (1.25 × input). Keep them in sync with the page.
///
/// Claude Haiku 5.5 bills prompts over 100K tokens at a higher rate. Fogón stores token usage per
/// run, not per request, so it cannot tell which requests crossed that line and uses the base
/// rate: the estimated cost of Haiku 5.5 runs with prompts over 100K tokens is lower than the
/// bill. No number for the higher rate is written here: the pricing page is the source.
const DEFAULTS: [(&str, &str, &str, &str, &str); 4] = [
    ("claude-fable-5-2", "8.00", "40.00", "0.20", "10.00"),
    ("claude-opus-5-5", "4.00", "20.00", "0.20", "5.00"),
    ("claude-sonnet-5-5", "2.00", "10.00", "0.10", "2.50"),
    ("claude-haiku-5-5", "0.10", "0.50", "0.01", "0.125"),
];

/// Price per model id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceTable(BTreeMap<String, Price>);

impl PriceTable {
    /// The prices shipped with Fogón.
    #[must_use]
    pub fn defaults() -> Self {
        let micros = |text: &str| parse_micro_usd(text).unwrap_or_default();
        Self(
            DEFAULTS
                .iter()
                .map(|&(model, input, output, cache_read, cache_write)| {
                    let price = Price {
                        input: micros(input),
                        output: micros(output),
                        cache_read: micros(cache_read),
                        cache_write: micros(cache_write),
                    };
                    (model.to_owned(), price)
                })
                .collect(),
        )
    }

    /// The table with `overrides` replacing (or adding) models, each as a whole.
    #[must_use]
    pub fn with_overrides(mut self, overrides: &[(String, Price)]) -> Self {
        self.0.extend(overrides.iter().cloned());
        self
    }

    /// The price of a model, when there is one.
    #[must_use]
    pub fn get(&self, model: &ModelId) -> Option<&Price> {
        self.0.get(model.as_str())
    }
}

/// The factory provider a usage row's provider id stands for: `claude` is `claude-code`; `codex` and
/// `gemini` are themselves; anything else keeps its own name.
#[must_use]
pub fn factory_provider(provider: &ProviderName) -> &str {
    match provider.as_str() {
        "claude" => Provider::ClaudeCode.id(),
        other => other,
    }
}

/// What the cost of a usage row depends on: prices, and billing per factory provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostRules {
    prices: PriceTable,
    billing: BTreeMap<&'static str, Billing>,
}

impl Default for CostRules {
    /// Default prices; every provider billed by API.
    fn default() -> Self {
        Self {
            prices: PriceTable::defaults(),
            billing: BTreeMap::new(),
        }
    }
}

impl CostRules {
    /// The default prices with the factory's overrides, and its billing per provider.
    #[must_use]
    pub fn from_factory(factory: &Factory) -> Self {
        Self {
            prices: PriceTable::defaults().with_overrides(factory.pricing()),
            billing: factory
                .providers()
                .iter()
                .map(|p| (p.id(), factory.billing(*p)))
                .collect(),
        }
    }

    /// How the provider is billed (`api` unless the factory says otherwise).
    #[must_use]
    pub fn billing_of(&self, provider: &ProviderName) -> Billing {
        self.billing
            .get(factory_provider(provider))
            .copied()
            .unwrap_or_default()
    }

    /// The factory providers billed by subscription, sorted.
    #[must_use]
    pub fn subscription_providers(&self) -> Vec<&'static str> {
        self.billing
            .iter()
            .filter(|(_, b)| **b == Billing::Subscription)
            .map(|(id, _)| *id)
            .collect()
    }

    /// The price of a model, when there is one.
    #[must_use]
    pub fn price(&self, model: &ModelId) -> Option<&Price> {
        self.prices.get(model)
    }

    /// The highest price per million tokens of any kind of any model of the table, in micro-USD:
    /// an upper bound for the cost of tokens whose model and kind are not known yet.
    #[must_use]
    pub fn highest_micro_usd_per_mtok(&self) -> u64 {
        self.prices
            .0
            .values()
            .flat_map(|p| [p.input, p.output, p.cache_read, p.cache_write])
            .max()
            .unwrap_or_default()
    }
}

/// The estimated cost of a group of usage rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cost {
    /// Sum of `tokens × price`, in micro-USD × 10^6.
    scaled: u128,
    priced_rows: u64,
    subscription_rows: u64,
    unpriced_rows: u64,
}

impl Cost {
    /// Adds one usage row; `None` when the sum, or a row counter, does not fit (it never wraps),
    /// or when the cost no longer fits in 64 bits of micro-USD. An unpriced `api` model is pushed
    /// to `unpriced`.
    #[must_use]
    pub fn add(
        mut self,
        rules: &CostRules,
        line: &UsageLine,
        unpriced: &mut Vec<ModelId>,
    ) -> Option<Self> {
        if rules.billing_of(&line.provider) == Billing::Subscription {
            self.subscription_rows = self.subscription_rows.checked_add(1)?;
        } else if let Some(price) = rules.price(&line.model) {
            self.scaled = self.scaled.checked_add(row_cost(line.tokens, price)?)?;
            self.priced_rows = self.priced_rows.checked_add(1)?;
        } else {
            self.unpriced_rows = self.unpriced_rows.checked_add(1)?;
            if !unpriced.contains(&line.model) {
                unpriced.push(line.model.clone());
            }
        }
        self.fits()
    }

    /// Adds the cost of another group; `None` as in [`Cost::add`].
    #[must_use]
    pub fn merge(self, other: Self) -> Option<Self> {
        Self {
            scaled: self.scaled.checked_add(other.scaled)?,
            priced_rows: self.priced_rows.checked_add(other.priced_rows)?,
            subscription_rows: self
                .subscription_rows
                .checked_add(other.subscription_rows)?,
            unpriced_rows: self.unpriced_rows.checked_add(other.unpriced_rows)?,
        }
        .fits()
    }

    /// `self` when the cost in micro-USD fits in 64 bits, so that showing it never fails.
    fn fits(self) -> Option<Self> {
        u64::try_from(round_div(self.scaled, MILLION)).ok()?;
        Some(self)
    }

    /// Whether at least one row has a cost.
    #[must_use]
    pub fn has_cost(&self) -> bool {
        self.priced_rows > 0
    }

    /// Whether every row has a cost (a group with no rows is complete).
    #[must_use]
    pub fn complete(&self) -> bool {
        self.subscription_rows == 0 && self.unpriced_rows == 0
    }

    /// Whether the group has rows and all of them are subscription.
    #[must_use]
    pub fn only_subscription(&self) -> bool {
        self.subscription_rows > 0 && self.priced_rows == 0 && self.unpriced_rows == 0
    }

    /// The cost in micro-USD, rounded half-up; `None` when no row has a cost (or it does not
    /// fit in 64 bits).
    #[must_use]
    pub fn micro_usd(&self) -> Option<u64> {
        if !self.has_cost() {
            return None;
        }
        u64::try_from(round_div(self.scaled, MILLION)).ok()
    }

    /// The cost in cents, rounded half-up; `None` when no row has a cost.
    #[must_use]
    pub fn cents(&self) -> Option<u64> {
        if !self.has_cost() {
            return None;
        }
        u64::try_from(round_div(self.scaled, MILLION * 10_000)).ok()
    }
}

fn round_div(value: u128, divisor: u128) -> u128 {
    value / divisor + u128::from(value % divisor >= divisor.div_ceil(2))
}

fn row_cost(tokens: TokenCounts, price: &Price) -> Option<u128> {
    [
        (tokens.input, price.input),
        (tokens.output, price.output),
        (tokens.cache_read, price.cache_read),
        (tokens.cache_write, price.cache_write),
    ]
    .into_iter()
    .try_fold(0u128, |sum, (count, per_million)| {
        sum.checked_add(u128::from(count) * u128::from(per_million))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(provider: &str, model: &str, each: u64) -> UsageLine {
        UsageLine {
            provider: ProviderName::new(provider).unwrap(),
            model: ModelId::new(model).unwrap(),
            tokens: TokenCounts {
                input: each,
                output: each,
                cache_read: each,
                cache_write: each,
            },
        }
    }

    #[test]
    fn ac17_sonnet_million_of_each_costs_14_60() {
        let mut unpriced = Vec::new();
        let cost = Cost::default()
            .add(
                &CostRules::default(),
                &line("claude", "claude-sonnet-5-5", 1_000_000),
                &mut unpriced,
            )
            .unwrap();
        assert_eq!(cost.micro_usd(), Some(14_600_000));
        assert_eq!(cost.cents(), Some(1460));
        assert!(cost.complete() && unpriced.is_empty());
    }

    #[test]
    fn defaults_are_the_table_of_the_spec() {
        let table = PriceTable::defaults();
        let haiku = table
            .get(&ModelId::new("claude-haiku-5-5").unwrap())
            .unwrap();
        assert_eq!(
            (
                haiku.input,
                haiku.output,
                haiku.cache_read,
                haiku.cache_write
            ),
            (100_000, 500_000, 10_000, 125_000)
        );
    }

    #[test]
    fn rounding_is_half_up() {
        assert_eq!(round_div(149, 100), 1);
        assert_eq!(round_div(150, 100), 2);
        assert_eq!(round_div(0, 100), 0);
    }

    #[test]
    fn unpriced_and_subscription_rows_make_a_cost_partial() {
        let mut unpriced = Vec::new();
        let rules = CostRules::default();
        let cost = Cost::default()
            .add(
                &rules,
                &line("claude", "claude-sonnet-5-5", 1),
                &mut unpriced,
            )
            .and_then(|c| c.add(&rules, &line("claude", "mystery", 1), &mut unpriced))
            .unwrap();
        assert!(cost.has_cost() && !cost.complete());
        assert_eq!(unpriced, [ModelId::new("mystery").unwrap()]);
        let only_unpriced = Cost::default()
            .add(&rules, &line("claude", "mystery", 1), &mut unpriced)
            .unwrap();
        assert_eq!(only_unpriced.micro_usd(), None);
        assert!(!only_unpriced.only_subscription());
    }

    #[test]
    fn provider_ids_map_to_the_factory_names() {
        let name = |s| ProviderName::new(s).unwrap();
        assert_eq!(factory_provider(&name("claude")), "claude-code");
        assert_eq!(factory_provider(&name("codex")), "codex");
        assert_eq!(factory_provider(&name("other")), "other");
    }

    fn rules_with_price(model: &str, price: Price) -> CostRules {
        CostRules {
            prices: PriceTable::defaults().with_overrides(&[(model.to_owned(), price)]),
            billing: BTreeMap::new(),
        }
    }

    #[test]
    fn a_cost_above_u64_micro_usd_is_an_error_not_no_cost() {
        // 10^14 tokens at 10^6 USD per million tokens is 10^20 micro-USD, above u64::MAX.
        let price = Price {
            input: 1_000_000_000_000,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        };
        let rules = rules_with_price("pricey", price);
        let big = UsageLine {
            provider: ProviderName::new("claude").unwrap(),
            model: ModelId::new("pricey").unwrap(),
            tokens: TokenCounts {
                input: 100_000_000_000_000,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            },
        };
        assert_eq!(Cost::default().add(&rules, &big, &mut Vec::new()), None);
        // Two halves that fit alone but not together are refused when merged.
        let half = UsageLine {
            tokens: TokenCounts {
                input: 10_000_000_000_000,
                ..big.tokens
            },
            ..big.clone()
        };
        let part = Cost::default()
            .add(&rules, &half, &mut Vec::new())
            .expect("fits");
        assert_eq!(part.micro_usd(), Some(10_000_000_000_000_000_000));
        assert_eq!(part.merge(part), None);
    }

    #[test]
    fn row_counters_never_wrap() {
        let full = Cost {
            priced_rows: u64::MAX,
            ..Cost::default()
        };
        assert_eq!(full.merge(full), None);
        let mut unpriced = Vec::new();
        let one = line("claude", "mystery", 1);
        let full = Cost {
            unpriced_rows: u64::MAX,
            ..Cost::default()
        };
        assert_eq!(full.add(&CostRules::default(), &one, &mut unpriced), None);
    }

    #[test]
    fn sums_that_do_not_fit_are_refused() {
        let mut unpriced = Vec::new();
        let rules = CostRules::default();
        let huge = line("claude", "claude-fable-5-2", u64::MAX);
        let mut cost = Cost::default();
        let mut refused = false;
        for _ in 0..8 {
            match cost.add(&rules, &huge, &mut unpriced) {
                Some(next) => cost = next,
                None => refused = true,
            }
        }
        assert!(refused || cost.micro_usd().is_none());
    }
}
