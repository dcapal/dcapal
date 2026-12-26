//! Storage of the markets of Yahoo listed assets (equities, funds, ETFs).
//!
//! A listed asset is a Yahoo `assets_data` row whose class is not cash. It has one market
//! row in `market_price` whose quote asset is a Yahoo cash row of the currency Yahoo lists
//! it in (minor units such as `GBp` normalized to the major unit), and whose id is the
//! natural one (`vwce.de/eur`, provider Yahoo). The catalog readers of the parent module
//! never see these rows.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use async_trait::async_trait;
use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use sqlx::{Postgres, Transaction, query, query_as, query_scalar};
use tracing::{debug, warn};

use super::QuoteRow;
use crate::{
    app::domain::{
        entity::MarketKey,
        listed::{ListedMarket, ListedMarketSeed, MINOR_UNITS},
        market_quote::{FailureKind, StoredQuote},
    },
    error::Result,
    ports::outbound::repository::{
        market_data::MarketDataRepository,
        postgres::types::{
            AssetClass as DbAssetClass, MetadataSource as DbMetadataSource, Provider as DbProvider,
        },
    },
};

/// Outbound port that gives newly stored Yahoo listed assets their market and first price.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait ListedMarketStore: Send + Sync {
    /// Creates the quote-currency row and the market of each seed (when missing) and
    /// stores the seed's first price unless a fresher one is already stored.
    ///
    /// A price in a minor unit is stored in the major unit; a price that is not
    /// positive is ignored. The asset rows must already be stored.
    async fn store_listed_markets(&self, seeds: &[ListedMarketSeed]) -> Result<()>;
}

/// Counts of what [`MarketDataRepository::ensure_listed_markets`] changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListedMarketChanges {
    /// Yahoo cash rows created for currencies no row existed for.
    pub quote_assets_created: u64,
    /// Markets created for listed assets that had none.
    pub markets_created: u64,
    /// Markets removed because the asset's currency no longer matches their quote.
    pub markets_replaced: u64,
    /// Listed assets whose market could not be created because its id is already taken by
    /// another pair of assets of the same provider (logged as a warning).
    pub markets_skipped: u64,
}

/// Selects the listed assets and the major currency of each, from `assets_data`.
///
/// Parameters: `$1` minor units, `$2` their major units, `$3` Yahoo provider, `$4` cash
/// class, `$5` the upper-case symbols to consider (`NULL` for every listed asset).
/// Assets whose currency is not a three-letter code (including none), symbols longer than
/// 64 characters, and symbols or currencies containing `/` (the
/// separator of market ids), are skipped: v1 accepts any text as a currency, and an
/// oversized value would exceed the index limit of the market tables.
const LISTED_ASSETS_SQL: &str = "WITH listed AS (
        SELECT b.id AS base_id, b.symbol,
               UPPER(BTRIM(COALESCE(m.major, b.currency))) AS quote_symbol
        FROM assets_data AS b
        LEFT JOIN UNNEST($1::text[], $2::text[]) AS m(raw, major)
          ON m.raw = BTRIM(b.currency)
        WHERE b.provider = $3::smallint AND b.asset_class <> $4::smallint
          AND ($5::text[] IS NULL OR b.symbol = ANY($5))
          AND BTRIM(b.currency) ~ '^[A-Za-z]{3}$'
          AND LENGTH(b.symbol) <= 64
          AND POSITION('/' IN b.symbol) = 0 AND POSITION('/' IN b.currency) = 0
    )";

/// A listed market as stored.
#[derive(sqlx::FromRow)]
struct ListedMarketRow {
    market_id: String,
    symbol: String,
    quote_symbol: String,
    previously_failed: bool,
}

impl MarketDataRepository {
    /// Makes every listed asset have exactly one market priced in its major currency.
    ///
    /// Idempotent and set-based: it creates the missing Yahoo cash quote-currency rows,
    /// the missing markets (unpriced) and removes markets left over from a currency
    /// change. Existing prices are kept. The price worker runs it each cycle, which
    /// covers listed assets stored by paths that do not go through onboarding.
    pub async fn ensure_listed_markets(&self) -> Result<ListedMarketChanges> {
        let mut tx = self.pool.begin().await?;
        let ensured = ensure_listed_markets_in(&mut tx, None).await?;
        tx.commit().await?;
        if ensured != ListedMarketChanges::default() {
            debug!(?ensured, "Ensured the markets of listed assets");
        }
        Ok(ensured)
    }

    /// Loads the markets of listed assets that are due a refresh, stalest first.
    ///
    /// Listings whose last refresh failed come after the healthy ones, so listings that
    /// keep failing cannot use up a pass before the healthy ones are reached. Within each
    /// group the order is by the later of the last stored price and the last recorded
    /// failure (never refreshed first), so a pass that is cut short resumes with the
    /// listings it has not reached. A listing whose last failure was `unavailable` (Yahoo knows no usable
    /// price) is left out until `retry_unavailable_after` has passed since that failure.
    pub async fn load_listed_markets(
        &self,
        retry_unavailable_after: Duration,
    ) -> Result<Vec<ListedMarket>> {
        let unavailable_prefix = format!("{}: ", <&str>::from(FailureKind::Unavailable));
        let rows = query_as::<_, ListedMarketRow>(
            "SELECT p.market_id, b.symbol, q.symbol AS quote_symbol,
                    (p.last_error IS NOT NULL) AS previously_failed
             FROM market_price AS p
             JOIN assets_data AS b ON b.id = p.base_asset_id
             JOIN assets_data AS q ON q.id = p.quote_asset_id
             WHERE p.provider = $1 AND b.provider = $1 AND b.asset_class <> $2
               AND NOT (
                   COALESCE(STARTS_WITH(p.last_error, $3), FALSE)
                   AND p.last_error_at > NOW() - MAKE_INTERVAL(secs => $4)
               )
             ORDER BY (p.last_error IS NOT NULL),
                      GREATEST(p.fetched_at, p.last_error_at) ASC NULLS FIRST, p.market_id",
        )
        .bind(DbProvider::YF)
        .bind(DbAssetClass::Cash)
        .bind(unavailable_prefix)
        .bind(retry_unavailable_after.as_secs_f64())
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| ListedMarket {
                key: MarketKey::yahoo(row.market_id),
                symbol: row.symbol,
                quote_currency: row.quote_symbol,
                previously_failed: row.previously_failed,
            })
            .collect())
    }

    /// Sets the currency of a client-supplied listed asset, returning whether it was
    /// updated.
    ///
    /// Provider-confirmed rows and cash rows are never touched, so a currency the
    /// provider vouched for stays. This writes `assets_data` directly: a
    /// `CachedAssetDirectory` keeps serving the old currency until its entry expires.
    pub async fn correct_client_supplied_currency(
        &self,
        symbol: &str,
        currency: &str,
    ) -> Result<bool> {
        let updated = query(
            "UPDATE assets_data SET currency = $1
             WHERE provider = $2 AND symbol = $3 AND asset_class <> $4 AND metadata_source = $5",
        )
        .bind(currency)
        .bind(DbProvider::YF)
        .bind(symbol)
        .bind(DbAssetClass::Cash)
        .bind(DbMetadataSource::ClientSupplied)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(updated > 0)
    }

    /// Returns which of the upper-case Yahoo `symbols` are stored in `assets_data`,
    /// whatever their class and whether or not they have a market.
    pub async fn find_stored_yahoo_symbols(&self, symbols: &[String]) -> Result<HashSet<String>> {
        let stored = query_scalar::<_, String>(
            "SELECT symbol FROM assets_data WHERE provider = $1 AND symbol = ANY($2)",
        )
        .bind(DbProvider::YF)
        .bind(symbols)
        .fetch_all(&self.pool)
        .await?;
        Ok(stored.into_iter().collect())
    }

    /// Reads the stored quote of listed assets by their upper-case Yahoo symbol.
    ///
    /// Symbols without a market are absent. Should an asset have several markets (a
    /// currency change not yet cleaned up), the most recently stored one answers.
    pub async fn find_listed_quotes(
        &self,
        symbols: &[String],
    ) -> Result<HashMap<String, StoredQuote>> {
        let rows = query_as::<_, QuoteRow>(
            "SELECT DISTINCT ON (b.symbol)
                    p.market_id, b.symbol AS base_symbol, q.symbol AS quote_symbol,
                    p.provider, p.price::float8 AS price, p.observed_at, p.fetched_at,
                    p.last_error, p.last_error_at
             FROM market_price AS p
             JOIN assets_data AS b ON b.id = p.base_asset_id
             JOIN assets_data AS q ON q.id = p.quote_asset_id
             WHERE p.provider = $1 AND b.provider = $1 AND b.asset_class <> $2
               AND b.symbol = ANY($3)
             ORDER BY b.symbol, p.fetched_at DESC NULLS LAST, p.market_id",
        )
        .bind(DbProvider::YF)
        .bind(DbAssetClass::Cash)
        .bind(symbols)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| (row.base_symbol.clone(), StoredQuote::from(row)))
            .collect())
    }
}

#[async_trait]
impl ListedMarketStore for MarketDataRepository {
    async fn store_listed_markets(&self, seeds: &[ListedMarketSeed]) -> Result<()> {
        if seeds.is_empty() {
            return Ok(());
        }
        let symbols = seeds
            .iter()
            .map(|seed| seed.asset.symbol().to_string())
            .collect::<Vec<_>>();

        let now = Timestamp::now();
        let (mut quotes, mut currencies, mut prices, mut observed) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for seed in seeds {
            let Some(first) = &seed.first_quote else {
                continue;
            };
            match first.normalized(now) {
                Ok(normalized) => {
                    quotes.push(seed.asset.symbol().to_string());
                    currencies.push(normalized.currency);
                    // The shortest round-trip text keeps the f64 exactly through NUMERIC.
                    prices.push(normalized.price.to_string());
                    observed.push(normalized.observed_at.to_sqlx());
                }
                Err(failure) => {
                    warn!(symbol = seed.asset.symbol(), %failure, "Ignoring the first price");
                }
            }
        }

        let mut tx = self.pool.begin().await?;
        ensure_listed_markets_in(&mut tx, Some(&symbols)).await?;
        // A price already stored by the worker with a newer observation is kept.
        query(
            "UPDATE market_price AS p
             SET price = u.price::numeric,
                 provider = $5,
                 observed_at = u.observed_at,
                 fetched_at = NOW(),
                 last_error = NULL,
                 last_error_at = NULL
             FROM UNNEST($1::text[], $2::text[], $3::text[], $4::timestamptz[])
                  AS u(symbol, quote, price, observed_at)
             JOIN assets_data AS b ON b.provider = $5 AND b.symbol = u.symbol
             JOIN assets_data AS q ON q.provider = $5 AND q.symbol = u.quote
             WHERE p.base_asset_id = b.id AND p.quote_asset_id = q.id
               AND (p.observed_at IS NULL OR p.observed_at < u.observed_at)",
        )
        .bind(&quotes)
        .bind(&currencies)
        .bind(&prices)
        .bind(&observed)
        .bind(DbProvider::YF)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Creates the missing quote-currency rows and markets of the selected listed assets
/// (all of them when `symbols` is `None`) and removes their obsolete markets.
async fn ensure_listed_markets_in(
    tx: &mut Transaction<'_, Postgres>,
    symbols: Option<&[String]>,
) -> Result<ListedMarketChanges> {
    let minor = MINOR_UNITS.iter().map(|(m, _)| *m).collect::<Vec<_>>();
    let major = MINOR_UNITS.iter().map(|(_, m)| *m).collect::<Vec<_>>();
    let symbols = symbols.map(<[String]>::to_vec);

    // Quote currencies are Yahoo cash rows. They are client-supplied (named after the
    // code) so the fiat seed can still name the catalog currencies later.
    let quote_assets_created = query(const_format::formatcp!(
        "{LISTED_ASSETS_SQL}
         INSERT INTO assets_data (id, provider, symbol, name, currency, asset_class, metadata_source)
         SELECT uuidv7(), d.* FROM (
             SELECT DISTINCT $3::smallint, quote_symbol, quote_symbol, quote_symbol,
                    $4::smallint, $6::smallint
             FROM listed
             WHERE quote_symbol <> ''
         ) AS d
         ON CONFLICT (provider, symbol) DO NOTHING"
    ))
    .bind(&minor)
    .bind(&major)
    .bind(DbProvider::YF)
    .bind(DbAssetClass::Cash)
    .bind(&symbols)
    .bind(DbMetadataSource::ClientSupplied)
    .execute(&mut **tx)
    .await?
    .rows_affected();

    // Only listings without a market for their pair are attempted: the steady state is
    // a single anti-join that finds nothing, not an insert attempt per listing. Of the
    // attempted ones, the clash of `(provider, market_id)` with the market of another
    // pair is swallowed by `ON CONFLICT DO NOTHING`, so `attempted - created` counts them.
    let (attempted, created) = query_as::<_, (i64, i64)>(const_format::formatcp!(
        "{LISTED_ASSETS_SQL}, missing AS (
             SELECT LOWER(l.symbol) || '/' || LOWER(l.quote_symbol) AS market_id,
                    l.base_id, q.id AS quote_id
             FROM listed AS l
             JOIN assets_data AS q ON q.provider = $3::smallint AND q.symbol = l.quote_symbol
             WHERE NOT EXISTS (
                 SELECT 1 FROM market_price AS p
                 WHERE p.provider = $3::smallint
                   AND p.base_asset_id = l.base_id AND p.quote_asset_id = q.id
             )
         ), inserted AS (
             INSERT INTO market_price (market_id, base_asset_id, quote_asset_id, provider)
             SELECT market_id, base_id, quote_id, $3::smallint FROM missing
             ON CONFLICT DO NOTHING
             RETURNING 1
         )
         SELECT (SELECT COUNT(*) FROM missing), (SELECT COUNT(*) FROM inserted)"
    ))
    .bind(&minor)
    .bind(&major)
    .bind(DbProvider::YF)
    .bind(DbAssetClass::Cash)
    .bind(&symbols)
    .fetch_one(&mut **tx)
    .await?;
    let markets_created = created.unsigned_abs();
    let markets_skipped = (attempted - created).unsigned_abs();

    // One market per listed asset: a market quoted in a currency the asset no longer
    // has (a client-supplied currency the provider corrected) goes away. Such a market
    // only appears together with a missing market for the new currency, so nothing is
    // replaced when nothing was missing.
    let markets_replaced = if attempted == 0 {
        0
    } else {
        query(const_format::formatcp!(
            "{LISTED_ASSETS_SQL}
             DELETE FROM market_price AS p
             USING listed AS l
             WHERE p.base_asset_id = l.base_id AND p.provider = $3::smallint
               AND p.market_id <> LOWER(l.symbol) || '/' || LOWER(l.quote_symbol)"
        ))
        .bind(&minor)
        .bind(&major)
        .bind(DbProvider::YF)
        .bind(DbAssetClass::Cash)
        .bind(&symbols)
        .execute(&mut **tx)
        .await?
        .rows_affected()
    };

    if markets_skipped > 0 {
        warn!(
            markets_skipped,
            "Listed asset markets skipped: market id already taken by another pair"
        );
    }

    Ok(ListedMarketChanges {
        quote_assets_created,
        markets_created,
        markets_replaced,
        markets_skipped,
    })
}
