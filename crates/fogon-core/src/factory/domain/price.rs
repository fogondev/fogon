//! Prices and billing of `factory.yaml`: exact integers, no floating point.

/// How a provider is paid for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Billing {
    /// Per token: an estimated cost is shown (the default).
    #[default]
    Api,
    /// Flat fee: tokens only, never a cost.
    Subscription,
}

impl Billing {
    /// Parses the value used in `factory.yaml`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "api" => Some(Self::Api),
            "subscription" => Some(Self::Subscription),
            _ => None,
        }
    }

    /// The value used in `factory.yaml` and in the JSON report.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Subscription => "subscription",
        }
    }
}

/// The price of a model: micro-USD per million tokens, for each of the four counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
}

/// Why a decimal price is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PriceError {
    /// Not a plain non-negative decimal number.
    #[error("must be a non-negative decimal number")]
    NotANumber,
    /// More than 6 decimal places.
    #[error("must have at most 6 decimal places")]
    TooPrecise,
    /// Above 1 000 000 USD per million tokens.
    #[error("must be at most 1000000")]
    TooLarge,
}

/// The most USD per million tokens a price may be.
const MAX_USD: u64 = 1_000_000;

/// Parses `12`, `2.5` or `0.125` into micro-USD, exactly, from the text.
///
/// # Errors
/// [`PriceError`] for a sign, an exponent, other characters, more than 6 decimals or a value
/// above 1 000 000.
pub fn parse_micro_usd(text: &str) -> Result<u64, PriceError> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty()
        || !digits(whole)
        || !digits(fraction)
        || (text.contains('.') && fraction.is_empty())
    {
        return Err(PriceError::NotANumber);
    }
    // Trailing zeros are not precision: `0.1000000` is fine.
    let fraction = fraction.trim_end_matches('0');
    if fraction.len() > 6 {
        return Err(PriceError::TooPrecise);
    }
    let whole: u64 = whole.parse().map_err(|_| PriceError::TooLarge)?;
    if whole > MAX_USD {
        return Err(PriceError::TooLarge);
    }
    let fraction_micros = format!("{fraction:0<6}")
        .parse::<u64>()
        .map_err(|_| PriceError::NotANumber)?;
    let micros = whole * 1_000_000 + fraction_micros;
    if micros > MAX_USD * 1_000_000 {
        return Err(PriceError::TooLarge);
    }
    Ok(micros)
}

#[cfg(test)]
mod tests {
    use super::{PriceError, parse_micro_usd};

    #[test]
    fn decimals_are_exact() {
        assert_eq!(parse_micro_usd("2.50"), Ok(2_500_000));
        assert_eq!(parse_micro_usd("0.1"), Ok(100_000));
        assert_eq!(parse_micro_usd("0.125"), Ok(125_000));
        assert_eq!(parse_micro_usd("0"), Ok(0));
        assert_eq!(parse_micro_usd("10"), Ok(10_000_000));
        assert_eq!(parse_micro_usd("0.100000"), Ok(100_000));
        assert_eq!(parse_micro_usd("0.1000000"), Ok(100_000));
        assert_eq!(parse_micro_usd("1000000"), Ok(1_000_000_000_000));
    }

    #[test]
    fn bad_numbers_are_refused() {
        assert_eq!(parse_micro_usd("0.1234567"), Err(PriceError::TooPrecise));
        assert_eq!(parse_micro_usd("1000000.01"), Err(PriceError::TooLarge));
        for bad in ["-1", "+1", "", ".5", "1.", "1e3", "abc", "1,5", " 1", "NaN"] {
            assert_eq!(parse_micro_usd(bad), Err(PriceError::NotANumber), "{bad:?}");
        }
    }

    #[test]
    fn billing_ids_round_trip() {
        use super::Billing;
        for billing in [Billing::Api, Billing::Subscription] {
            assert_eq!(Billing::parse(billing.id()), Some(billing));
        }
        assert_eq!(Billing::parse("monthly"), None);
    }
}
