//! Yahoo-listed assets (equities, funds, ETFs) and their stored prices.
//!
//! A listed asset is a Yahoo `assets_data` row whose class is not cash. Each one has a
//! single market priced in the major unit of the currency Yahoo lists it in. The market id
//! is the natural one (`vwce.de/eur`); markets are keyed by provider and id, so a Yahoo
//! `ETH` quoted in USD and the Kraken `ETH` (both `eth/usd`) are different markets.

use jiff::Timestamp;

use crate::{
    DateTime,
    app::domain::{
        asset::AssetRef,
        entity::{MarketId, MarketKey},
        market_quote::{PriceFailure, validate_price},
    },
};

/// Prefix of the key under which the stored quote of a listed asset is cached.
const LISTED_QUOTE_KEY_PREFIX: &str = "yf:";

/// Minor currency units that Yahoo reports as the quote currency of a listing, with the
/// major currency they are a hundredth of. Matching is case-sensitive: `GBp` is pence
/// while `GBP` is pounds.
///
/// - `GBp` (pence; London listings) and `GBX` (the same unit, spelled that way by some
///   feeds).
/// - `ZAc` (South African cents; Johannesburg listings).
/// - `ILA` and `ILa` (agorot; Tel Aviv listings).
///
/// Yahoo is known to label some pence-priced London listings `GBP`; that cannot be
/// detected from the reply and is not corrected. The migration that backfills listed
/// markets (`20260924000000_listed_asset_markets`) mirrors this table in SQL.
pub const MINOR_UNITS: [(&str, &str); 5] = [
    ("GBp", "GBP"),
    ("GBX", "GBP"),
    ("ZAc", "ZAR"),
    ("ILA", "ILS"),
    ("ILa", "ILS"),
];

/// Number of minor units in one major unit.
const MINOR_PER_MAJOR: f64 = 100.0;

/// A price Yahoo reported for a listed symbol, exactly as Yahoo spells it.
///
/// The price is positive and finite and is expressed in `currency`, which may be a minor
/// unit; use [`ListedQuote::normalized`] to get the major unit.
#[derive(Debug, Clone, PartialEq)]
pub struct ListedQuote {
    /// Strictly positive price.
    pub price: f64,
    /// Currency exactly as Yahoo spells it (`GBp` is pence).
    pub currency: String,
    /// When Yahoo observed the price (`regularMarketTime`), when it says so.
    pub observed_at: Option<DateTime>,
}

// A quote's price is validated finite, so equality is reflexive.
impl Eq for ListedQuote {}

/// A listed price in the major unit of its currency, ready to be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedListedQuote {
    /// Upper-case major currency code.
    pub currency: String,
    /// Strictly positive price of one unit in `currency`.
    pub price: f64,
    /// When Yahoo observed the price, or the time it was fetched when Yahoo gave none.
    pub observed_at: DateTime,
}

impl ListedQuote {
    /// Converts the price to the major unit of its currency.
    ///
    /// `fetched_at` stands in for the observation time when Yahoo reported none.
    pub fn normalized(&self, fetched_at: Timestamp) -> Result<NormalizedListedQuote, PriceFailure> {
        let (currency, price) = price_in_major_unit(&self.currency, self.price);
        Ok(NormalizedListedQuote {
            currency,
            price: validate_price(price)?,
            observed_at: self.observed_at.unwrap_or(fetched_at),
        })
    }
}

/// Converts a price quoted in `currency` to the major unit: `(GBp, 1234)` becomes
/// `(GBP, 12.34)`. Other currencies only change to upper case.
pub fn price_in_major_unit(currency: &str, price: f64) -> (String, f64) {
    let currency = currency.trim();
    match MINOR_UNITS.iter().find(|(minor, _)| *minor == currency) {
        Some((_, major)) => ((*major).to_string(), price / MINOR_PER_MAJOR),
        None => (currency.to_ascii_uppercase(), price),
    }
}

/// Returns the upper-case major currency a listing quoted in `currency` is stored in.
pub fn major_currency(currency: &str) -> String {
    price_in_major_unit(currency, 1.0).0
}

/// Builds the id of the market of a listed `symbol` priced in the major currency `quote`
/// (a Yahoo market: its key is `MarketKey::yahoo(id)`).
pub fn listed_market_id(symbol: &str, quote: &str) -> MarketId {
    format!("{}/{}", symbol.to_lowercase(), quote.to_lowercase())
}

/// Key under which the stored quote of a listed `symbol` is cached. The market of a
/// listed asset depends on its currency, which readers do not know; the key has no `/`, so
/// it never collides with a market id.
pub fn listed_quote_cache_key(symbol: &str) -> MarketKey {
    MarketKey::yahoo(format!(
        "{LISTED_QUOTE_KEY_PREFIX}{}",
        symbol.to_lowercase()
    ))
}

/// A stored market of a listed asset, as the price worker refreshes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedMarket {
    /// Key of the market (its provider is Yahoo).
    pub key: MarketKey,
    /// Upper-case Yahoo symbol of the base asset.
    pub symbol: String,
    /// Upper-case major currency the market is priced in.
    pub quote_currency: String,
    /// Whether the last refresh of the listing failed (a failure is recorded next to it).
    pub previously_failed: bool,
}

/// The first price of a listed asset, read from the reply that resolved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstListedQuote {
    /// The asset the price belongs to.
    pub asset: AssetRef,
    /// The price as Yahoo reported it.
    pub quote: ListedQuote,
}

/// A listed asset that onboarding wants a market for, with its first price when known.
#[derive(Debug, Clone, PartialEq)]
pub struct ListedMarketSeed {
    /// The asset (Yahoo, symbol).
    pub asset: AssetRef,
    /// The first price from the lookup response, when Yahoo gave one.
    pub first_quote: Option<ListedQuote>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_units_are_stored_as_the_major_unit() {
        // GIVEN prices Yahoo quotes in pence, South African cents and agorot,
        // WHEN they are normalized,
        // THEN each becomes a hundredth in GBP, ZAR and ILS.
        for (minor, major) in [
            ("GBp", "GBP"),
            ("GBX", "GBP"),
            ("ZAc", "ZAR"),
            ("ILA", "ILS"),
            ("ILa", "ILS"),
        ] {
            let (currency, price) = price_in_major_unit(minor, 1234.0);

            assert_eq!(currency, major);
            assert!((price - 12.34).abs() < 1e-9, "{minor}: {price}");
        }
    }

    #[test]
    fn major_units_are_kept_and_case_matters() {
        // GIVEN prices quoted in major units, including pounds spelled `GBP`,
        // WHEN they are normalized,
        // THEN the price is unchanged: only the exact minor-unit spelling is divided.
        assert_eq!(price_in_major_unit("GBP", 12.5), ("GBP".to_string(), 12.5));
        assert_eq!(price_in_major_unit(" eur ", 3.0), ("EUR".to_string(), 3.0));
        assert_eq!(price_in_major_unit("gbp", 3.0), ("GBP".to_string(), 3.0));
    }

    #[test]
    fn listed_market_ids_are_natural() {
        // GIVEN a London listing quoted in pence and a US listing,
        // WHEN their market ids are built,
        // THEN the ids are the lower-case symbol and the major currency, and the quote
        // cache key keeps the `yf:` prefix, so it never equals a market id.
        assert_eq!(listed_market_id("VOD.L", "GBP"), "vod.l/gbp");
        assert_eq!(listed_market_id("ETH", "USD"), "eth/usd");
        assert_eq!(
            listed_quote_cache_key("ETH"),
            MarketKey::yahoo("yf:eth".to_string())
        );
    }

    #[test]
    fn a_quote_without_observation_time_uses_the_fetch_time() {
        // GIVEN a Yahoo quote without `regularMarketTime`,
        // WHEN it is normalized at a fetch time,
        // THEN the fetch time is the observation time.
        let fetched = Timestamp::from_second(1_700_000_000).unwrap();
        let quote = ListedQuote {
            price: 10.0,
            currency: "EUR".into(),
            observed_at: None,
        };

        assert_eq!(quote.normalized(fetched).unwrap().observed_at, fetched);
    }
}
