use std::collections::HashSet;

use dcapal_backend::{
    app::domain::entity::{Asset, AssetKind, Crypto, Fiat, Market, MarketKey, Price},
    ports::outbound::repository::{
        ImportedRepository, MiscRepository, StatsRepository,
        market_data::{MarketDataRepository, MarketPriceFailure, MarketPriceUpdate},
        postgres::types::Provider as DbProvider,
    },
};
use jiff::{civil::date, tz::TimeZone};
use sqlx::PgPool;

mod common;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn crypto(id: &str) -> Asset {
    Asset::Crypto(Crypto::new_with_id(id.to_string()))
}

fn fiat(id: &str, name: &str) -> Asset {
    Asset::Fiat(Fiat::new(id.to_string(), name.to_string()))
}

fn price(value: f64, minute: i8) -> Price {
    Price::new(
        value,
        date(2026, 11, 15)
            .at(10, minute, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp(),
    )
}

/// Stores btc, eth, eur and usd in the catalog.
async fn seed_catalog(repo: &MarketDataRepository) -> TestResult {
    for asset in [
        crypto("eth"),
        crypto("btc"),
        fiat("usd", "US Dollar"),
        fiat("eur", "Euro"),
    ] {
        repo.store_asset(&asset).await?;
    }
    Ok(())
}

/// The key of a market whose base is `base`: fiat bases are Yahoo's, others Kraken's.
fn key(id: &str) -> MarketKey {
    if ["eur/", "usd/"].iter().any(|fiat| id.starts_with(fiat)) {
        MarketKey::yahoo(id)
    } else {
        MarketKey::kraken(id)
    }
}

fn update(market: &MarketKey, price: Price) -> MarketPriceUpdate<'_> {
    MarketPriceUpdate { key: market, price }
}

async fn seed_market(
    repo: &MarketDataRepository,
    base: &Asset,
    quote: &Asset,
    price: Option<Price>,
) -> TestResult {
    let id = dcapal_backend::app::domain::entity::market_id(base.id(), quote.id());
    repo.store_market(&Market::new(id, base.clone(), quote.clone(), price))
        .await?;
    Ok(())
}

/// Inserts a client-supplied (unconfirmed) `assets_data` row, as v1 synchronization does.
async fn insert_client_asset(
    pool: &PgPool,
    provider: i16,
    symbol: &str,
    class: i16,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO assets_data (id, provider, symbol, name, currency, asset_class)
         VALUES (uuidv7(), $1, $2, 'Client name', 'EUR', $3)",
    )
    .bind(provider)
    .bind(symbol)
    .bind(class)
    .execute(pool)
    .await?;
    Ok(())
}

/// GIVEN an empty catalog, WHEN crypto and fiat assets are stored,
/// THEN reads are per kind (in no guaranteed order), and provider-confirmed rows are
/// never renamed by a later store.
#[sqlx::test(migrations = "../../migrations")]
async fn catalog_reads_are_per_kind(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    assert!(!repo.has_crypto_assets().await?);

    seed_catalog(&repo).await?;
    repo.store_asset(&fiat("eur", "Euro (updated)")).await?;

    assert!(repo.has_crypto_assets().await?);
    let cryptos = repo.load_assets_by_type(AssetKind::Crypto).await?;
    let mut ids = cryptos.iter().map(|a| a.id().as_str()).collect::<Vec<_>>();
    ids.sort_unstable();
    assert_eq!(ids, ["btc", "eth"]);

    let mut fiats = repo.load_assets_by_type(AssetKind::Fiat).await?;
    fiats.sort_by(|a, b| a.id().cmp(b.id()));
    assert_eq!(
        serde_json::to_value(&fiats)?,
        serde_json::json!([
            {"type": "Fiat", "id": "eur", "symbol": "Euro"},
            {"type": "Fiat", "id": "usd", "symbol": "US Dollar"},
        ])
    );
    assert!(repo.find_asset(&"btc".to_string()).await?.is_some());
    assert!(repo.find_asset(&"doge".to_string()).await?.is_none());
    Ok(())
}

/// GIVEN client-supplied rows (Kraken crypto, Yahoo cash and a Yahoo currency ticker
/// that Yahoo itself confirmed) next to the catalog,
/// WHEN the catalog is read,
/// THEN only catalog crypto and the fiat catalog symbols are listed or found, and a
/// client-supplied crypto row is kept by name but marked confirmed when stored.
#[sqlx::test(migrations = "../../migrations")]
async fn only_confirmed_catalog_rows_are_visible(pool: PgPool) -> TestResult {
    use dcapal_backend::ports::outbound::repository::postgres::types::{AssetClass, Provider};
    let (kraken, yf) = (i16::from(Provider::Kraken), i16::from(Provider::YF));
    let (crypto_class, cash) = (i16::from(AssetClass::Crypto), i16::from(AssetClass::Cash));
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    insert_client_asset(&pool, kraken, "DOGE", crypto_class).await?;
    insert_client_asset(&pool, yf, "CHF", cash).await?;
    sqlx::query(
        "INSERT INTO assets_data
             (id, provider, symbol, name, currency, asset_class, metadata_source)
         VALUES (uuidv7(), $1, 'EURUSD=X', 'EUR/USD', 'USD', $2, 1)",
    )
    .bind(yf)
    .bind(cash)
    .execute(&pool)
    .await?;

    assert!(repo.find_asset(&"doge".to_string()).await?.is_none());
    assert!(repo.find_asset(&"chf".to_string()).await?.is_none());
    assert!(repo.find_asset(&"eurusd=x".to_string()).await?.is_none());
    let cryptos = repo.load_assets_by_type(AssetKind::Crypto).await?;
    assert_eq!(cryptos.len(), 2);
    let fiats = repo.load_assets_by_type(AssetKind::Fiat).await?;
    assert_eq!(fiats.len(), 2);

    repo.store_asset(&crypto("doge")).await?;
    let (name, source): (String, i16) =
        sqlx::query_as("SELECT name, metadata_source FROM assets_data WHERE symbol = 'DOGE'")
            .fetch_one(&pool)
            .await?;
    assert_eq!((name.as_str(), source), ("Client name", 1));
    assert!(repo.find_asset(&"doge".to_string()).await?.is_some());

    repo.store_asset(&fiat("chf", "Swiss franc")).await?;
    let name: String = sqlx::query_scalar("SELECT name FROM assets_data WHERE symbol = 'CHF'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(name, "Swiss franc");
    Ok(())
}

/// GIVEN stored markets with and without a price, WHEN they are read,
/// THEN each carries its assets and its price only when one was stored.
#[sqlx::test(migrations = "../../migrations")]
async fn markets_are_read_with_assets_and_optional_price(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    seed_catalog(&repo).await?;
    let (btc, eth, eur) = (crypto("btc"), crypto("eth"), fiat("eur", "Euro"));
    seed_market(&repo, &btc, &eur, Some(price(50_000.5, 1))).await?;
    seed_market(&repo, &eth, &eur, None).await?;

    let btceur = repo.find_market(&key("btc/eur")).await?.unwrap();
    assert_eq!(btceur.pair, "BTC/EUR");
    let stored = btceur.price().unwrap();
    assert_eq!((stored.price, stored.ts), (50_000.5, price(0.0, 1).ts));
    assert!(
        repo.find_market(&key("eth/eur"))
            .await?
            .unwrap()
            .price()
            .is_none()
    );
    assert!(repo.find_market(&key("nope/eur")).await?.is_none());

    let found = repo
        .find_markets(&[key("eth/eur"), key("nope/eur"), key("btc/eur")])
        .await?;
    assert_eq!(
        found.iter().map(Option::is_some).collect::<Vec<_>>(),
        [true, false, true]
    );
    assert_eq!(repo.load_markets().await?.len(), 2);
    Ok(())
}

/// GIVEN a market with a price, WHEN a batch of updates is upserted (duplicates, an unknown
/// market and a NaN included), THEN known markets take the last finite price and the rest is skipped.
#[sqlx::test(migrations = "../../migrations")]
async fn batch_upsert_replaces_prices_and_skips_unknown_markets(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    let (btc, eth, eur) = (crypto("btc"), crypto("eth"), fiat("eur", "Euro"));
    seed_market(&repo, &btc, &eur, Some(price(1.0, 0))).await?;
    seed_market(&repo, &eth, &eur, None).await?;

    let (btceur, etheur, gone) = (key("btc/eur"), key("eth/eur"), key("gone/eur"));
    let stored = repo
        .upsert_prices(&[
            update(&btceur, price(2.0, 1)),
            update(&btceur, price(3.0, 2)),
            update(&etheur, price(f64::NAN, 2)),
            update(&gone, price(9.0, 2)),
        ])
        .await?;

    assert_eq!(stored, 1);
    let btceur_px = repo.find_market(&btceur).await?.unwrap();
    assert_eq!(btceur_px.price().unwrap().price, 3.0);
    assert!(repo.find_market(&etheur).await?.unwrap().price().is_none());
    let (provider, error): (i16, Option<String>) =
        sqlx::query_as("SELECT provider, last_error FROM market_price WHERE price = 3")
            .fetch_one(&pool)
            .await?;
    // The provider of a market is its base asset's: a price never changes it.
    assert_eq!((provider, error), (i16::from(DbProvider::Kraken), None));
    Ok(())
}

/// GIVEN prices from tiny to huge, WHEN stored and read back, THEN the f64 is bit-identical.
#[sqlx::test(migrations = "../../migrations")]
async fn prices_round_trip_exactly(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    seed_catalog(&repo).await?;
    let (btc, eur) = (crypto("btc"), fiat("eur", "Euro"));
    seed_market(&repo, &btc, &eur, None).await?;
    let id = key("btc/eur");

    for value in [
        1e-9,
        0.1 + 0.2,
        123_456.789_012_345_67,
        1.7e300,
        f64::MIN_POSITIVE,
    ] {
        repo.upsert_prices(&[update(&id, price(value, 0))]).await?;
        let read = repo.find_market(&id).await?.unwrap().price().unwrap().price;
        assert_eq!(read.to_bits(), value.to_bits(), "{value}");
    }
    Ok(())
}

/// GIVEN 600 markets, WHEN all prices are written in one call, THEN every market has its price.
#[sqlx::test(migrations = "../../migrations")]
async fn large_worker_batch_is_stored(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    seed_catalog(&repo).await?;
    let eur = fiat("eur", "Euro");
    let ids = (0..600)
        .map(|i| key(&format!("a{i}/eur")))
        .collect::<Vec<_>>();
    for i in 0..600 {
        let base = crypto(&format!("a{i}"));
        repo.store_asset(&base).await?;
        seed_market(&repo, &base, &eur, None).await?;
    }

    let updates = ids
        .iter()
        .enumerate()
        .map(|(i, id)| update(id, price(i as f64 + 1.0, 0)))
        .collect::<Vec<_>>();
    assert_eq!(repo.upsert_prices(&updates).await?, 600);
    assert!(
        repo.load_markets()
            .await?
            .iter()
            .all(|m| m.price().is_some())
    );
    Ok(())
}

/// GIVEN stored crypto markets and a Yahoo FX market, WHEN reconciling against a Kraken
/// snapshot, THEN crypto markets outside it are deleted with their prices, the FX market is
/// kept, and an empty snapshot is rejected without deleting anything.
#[sqlx::test(migrations = "../../migrations")]
async fn reconciliation_deletes_only_crypto_markets_outside_the_snapshot(
    pool: PgPool,
) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    let (btc, eth, eur, usd) = (
        crypto("btc"),
        crypto("eth"),
        fiat("eur", "Euro"),
        fiat("usd", "US Dollar"),
    );
    seed_market(&repo, &btc, &eur, Some(price(1.0, 0))).await?;
    seed_market(&repo, &eth, &eur, Some(price(2.0, 0))).await?;
    repo.store_market(&Market::new(
        "eur/usd".into(),
        eur.clone(),
        usd,
        Some(price(1.1, 0)),
    ))
    .await?;

    assert!(repo.delete_markets_not_in(&HashSet::new()).await.is_err());
    assert_eq!(repo.load_markets().await?.len(), 3);

    let keep = HashSet::from(["btc/eur".to_string()]);
    assert_eq!(
        repo.delete_markets_not_in(&keep).await?,
        [MarketKey::kraken("eth/eur")]
    );
    assert_eq!(repo.load_markets().await?.len(), 2);
    let prices: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM market_price")
        .fetch_one(&pool)
        .await?;
    assert_eq!(prices, 2);
    assert!(repo.find_market(&key("eur/usd")).await?.is_some());
    Ok(())
}

/// GIVEN a stored catalog, WHEN several assets are looked up at once with repeated,
/// mixed-case and unknown ids, THEN the result is aligned with the input, and an empty
/// input returns an empty result.
#[sqlx::test(migrations = "../../migrations")]
async fn find_assets_is_aligned_with_the_requested_ids(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    seed_catalog(&repo).await?;

    let found = repo.find_assets(&["EUR", "nope", "btc", "eur"]).await?;

    let ids = found
        .iter()
        .map(|a| a.as_ref().map(|a| a.id().clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            Some("eur".to_string()),
            None,
            Some("btc".to_string()),
            Some("eur".to_string())
        ]
    );
    assert!(repo.find_assets(&[] as &[&str]).await?.is_empty());
    Ok(())
}

/// GIVEN a client-supplied crypto and fiat row, WHEN a batch of assets is stored together
/// with a duplicate, THEN the fiat row takes the catalog name, the crypto row keeps its name
/// and both become confirmed, new assets are inserted, and an empty batch is a no-op.
#[sqlx::test(migrations = "../../migrations")]
async fn store_assets_batches_inserts_and_confirmations(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    insert_client_asset(&pool, 1, "DOGE", 1).await?;
    insert_client_asset(&pool, 2, "EUR", 3).await?;

    repo.store_assets(&[]).await?;
    repo.store_assets(&[
        crypto("doge"),
        fiat("eur", "Euro"),
        crypto("btc"),
        crypto("btc"),
    ])
    .await?;

    let rows: Vec<(String, String, i16)> =
        sqlx::query_as("SELECT symbol, name, metadata_source FROM assets_data ORDER BY symbol")
            .fetch_all(&pool)
            .await?;
    assert_eq!(
        rows,
        [
            ("BTC".to_string(), "BTC".to_string(), 1),
            ("DOGE".to_string(), "Client name".to_string(), 1),
            ("EUR".to_string(), "Euro".to_string(), 1),
        ]
    );
    Ok(())
}

/// GIVEN a catalog, WHEN several markets are stored in one call in any order, with a repeated
/// market, THEN every market is inserted once, priced markets keep the last price, and an empty
/// batch is a no-op.
#[sqlx::test(migrations = "../../migrations")]
async fn store_markets_inserts_a_batch_regardless_of_order(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    seed_catalog(&repo).await?;
    let (btc, eth, eur) = (crypto("btc"), crypto("eth"), fiat("eur", "Euro"));
    let btceur = Market::new(
        "btc/eur".into(),
        btc.clone(),
        eur.clone(),
        Some(price(1.0, 0)),
    );
    let btceur_newer = Market::new("btc/eur".into(), btc, eur.clone(), Some(price(3.0, 1)));
    let etheur = Market::new("eth/eur".into(), eth, eur, None);

    repo.store_markets(&[]).await?;
    repo.store_markets(&[&etheur, &btceur, &btceur_newer])
        .await?;

    assert_eq!(repo.load_markets().await?.len(), 2);
    let stored = repo.find_market(&key("btc/eur")).await?.unwrap();
    assert_eq!(stored.price().unwrap().price, 3.0);
    assert!(
        repo.find_market(&key("eth/eur"))
            .await?
            .unwrap()
            .price()
            .is_none()
    );
    Ok(())
}

/// GIVEN a catalog missing one asset, WHEN a batch holding a valid market and a market of the
/// missing asset is stored, THEN the call fails naming the market and nothing is written, not
/// even the valid market.
#[sqlx::test(migrations = "../../migrations")]
async fn store_markets_rolls_back_the_whole_batch_on_a_missing_asset(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);
    seed_catalog(&repo).await?;
    let (btc, eur) = (crypto("btc"), fiat("eur", "Euro"));
    let valid = Market::new(
        "btc/eur".into(),
        btc.clone(),
        eur.clone(),
        Some(price(1.0, 0)),
    );
    let orphan = Market::new("doge/eur".to_string(), crypto("doge"), eur, None);

    let result = repo.store_markets(&[&valid, &orphan]).await;

    assert!(
        matches!(result, Err(dcapal_backend::error::DcaError::RepositoryStoreFailure(id, _)) if id == "doge/eur")
    );
    assert!(repo.load_markets().await?.is_empty());
    Ok(())
}

/// GIVEN a fresh database, WHEN the catalog is stored with assets and markets together and one
/// market references an unknown asset, THEN neither the assets nor the markets are written.
#[sqlx::test(migrations = "../../migrations")]
async fn store_catalog_is_all_or_nothing(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    let (usd, eur) = (fiat("usd", "US Dollar"), fiat("eur", "Euro"));
    let eurusd = Market::new("eur/usd".into(), eur.clone(), usd.clone(), None);
    let broken = Market::new("eurchf".into(), eur.clone(), fiat("chf", "Franc"), None);

    let failed = repo
        .store_catalog(&[usd.clone(), eur.clone()], &[&eurusd, &broken])
        .await;
    assert!(failed.is_err());
    let assets: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assets_data")
        .fetch_one(&pool)
        .await?;
    assert_eq!(assets, 0);

    repo.store_catalog(&[usd, eur], &[&eurusd]).await?;
    assert_eq!(repo.load_markets().await?.len(), 1);
    Ok(())
}

/// GIVEN a fresh database, WHEN runtime state is written, THEN markers, counters, visitors and
/// imported portfolios behave as they did on Redis, including the expiry of transfers.
#[sqlx::test(migrations = "../../migrations")]
async fn runtime_state_is_persisted(pool: PgPool) -> TestResult {
    let misc = MiscRepository::new(pool.clone());
    assert!(misc.get_discovery_completed().await?.is_none());
    let ts = date(2026, 11, 15)
        .at(1, 2, 3, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .unwrap()
        .timestamp();
    misc.set_discovery_completed(ts).await?;
    assert_eq!(misc.get_discovery_completed().await?, Some(ts));

    let stats = StatsRepository::new(pool.clone());
    assert_eq!(stats.bump_visit("1.2.3.4").await?, 1);
    assert_eq!(stats.bump_visit("1.2.3.4").await?, 2);
    assert_eq!(stats.fetch_all_visitors().await?["1.2.3.4"], 2);
    assert_eq!(stats.get_imported_portfolio_count().await?, 0);
    assert_eq!(stats.increase_imported_portfolio_count().await?, 1);

    let imported = ImportedRepository::new(pool.clone());
    let payload = serde_json::json!({"name": "pf"});
    let stored = imported.store_portfolio(&payload).await?;
    let id = stored.id.simple().to_string();
    assert_eq!(imported.find_portfolio(&id).await?, Some(payload));
    assert_eq!(imported.find_portfolio("not-a-uuid").await?, None);

    sqlx::query("UPDATE imported_portfolio SET expires_at = NOW() - INTERVAL '1 second'")
        .execute(&pool)
        .await?;
    assert_eq!(imported.find_portfolio(&id).await?, None);
    Ok(())
}

/// Reads `(price, last_error, last_error_at is set)` of the `btceur` market.
async fn price_and_error(pool: &PgPool) -> sqlx::Result<(Option<String>, Option<String>, bool)> {
    sqlx::query_as("SELECT price::text, last_error, last_error_at IS NOT NULL FROM market_price")
        .fetch_one(pool)
        .await
}

/// GIVEN a market with a stored price,
/// WHEN a refresh failure is recorded, and later a fresh price is stored,
/// THEN the failure sits next to the unchanged last known price, and the fresh price
/// clears the failure.
#[sqlx::test(migrations = "../../migrations")]
async fn recorded_failure_keeps_the_last_known_price_until_a_new_price_clears_it(
    pool: PgPool,
) -> TestResult {
    use dcapal_backend::{
        app::domain::market_quote::PriceFailure,
        ports::outbound::repository::market_data::MarketPriceFailure,
    };
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    seed_market(
        &repo,
        &crypto("btc"),
        &fiat("eur", "Euro"),
        Some(price(40_000.5, 1)),
    )
    .await?;
    let market = key("btc/eur");
    let failure = PriceFailure::provider_error("Kraken answered HTTP 503");

    let recorded = repo
        .record_price_failures(&[
            MarketPriceFailure {
                key: &market,
                failure: &failure,
            },
            MarketPriceFailure {
                key: &key("unknown/eur"),
                failure: &failure,
            },
        ])
        .await?;

    assert_eq!(recorded, 1);
    let (stored_price, error, has_error_time) = price_and_error(&pool).await?;
    assert_eq!(stored_price.as_deref(), Some("40000.5"));
    assert_eq!(
        error.as_deref(),
        Some("providerError: Kraken answered HTTP 503")
    );
    assert!(has_error_time);

    let fresh = [update(&market, price(41_000.0, 5))];
    repo.upsert_prices(&fresh).await?;
    let (stored_price, error, has_error_time) = price_and_error(&pool).await?;
    assert_eq!(stored_price.as_deref(), Some("41000"));
    assert_eq!((error, has_error_time), (None, false));
    Ok(())
}

/// GIVEN a market with a stored price,
/// WHEN zero, negative and non-finite prices are submitted,
/// THEN none is stored and the last known price is kept.
#[sqlx::test(migrations = "../../migrations")]
async fn non_positive_prices_are_never_stored(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    seed_market(
        &repo,
        &crypto("btc"),
        &fiat("eur", "Euro"),
        Some(price(10.0, 1)),
    )
    .await?;
    let id = key("btc/eur");

    for bad in [0.0, -3.0, f64::NAN, f64::INFINITY] {
        let stored = repo.upsert_prices(&[update(&id, price(bad, 9))]).await?;
        assert_eq!(stored, 0, "{bad}");
    }

    assert_eq!(price_and_error(&pool).await?.0.as_deref(), Some("10"));
    Ok(())
}

/// GIVEN a Kraken catalog with BTC (priced in USD), WBTC and ETH, plus a client-supplied
/// DOGE row,
/// WHEN the catalog is searched by symbol text, by a wildcard character, and with a limit,
/// THEN matches are case-insensitive substrings with the exact symbol first, wildcards are
/// literal, unconfirmed rows never match, and the USD price availability is reported.
#[sqlx::test(migrations = "../../migrations")]
async fn crypto_catalog_search_matches_literally_and_reports_price_availability(
    pool: PgPool,
) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    for asset in [
        crypto("btc"),
        crypto("wbtc"),
        crypto("eth"),
        fiat("usd", "US Dollar"),
    ] {
        repo.store_asset(&asset).await?;
    }
    seed_market(
        &repo,
        &crypto("btc"),
        &fiat("usd", "US Dollar"),
        Some(price(40_000.0, 1)),
    )
    .await?;
    seed_market(&repo, &crypto("eth"), &fiat("usd", "US Dollar"), None).await?;
    insert_client_asset(&pool, 1, "DOGE", 4).await?;

    let hits = repo.search_crypto_catalog("bTc", 10).await?;
    let found = hits
        .iter()
        .map(|h| (h.symbol.as_str(), h.priced))
        .collect::<Vec<_>>();
    assert_eq!(found, [("BTC", true), ("WBTC", false)]);

    assert_eq!(repo.search_crypto_catalog("b", 1).await?.len(), 1);
    assert!(repo.search_crypto_catalog("%", 10).await?.is_empty());
    assert!(repo.search_crypto_catalog("_", 10).await?.is_empty());
    assert!(repo.search_crypto_catalog("doge", 10).await?.is_empty());
    let eth = repo.search_crypto_catalog("eth", 10).await?;
    assert_eq!((eth[0].symbol.as_str(), eth[0].priced), ("ETH", false));
    Ok(())
}

/// GIVEN legacy rows holding a zero price and a negative price,
/// WHEN their quotes are read,
/// THEN neither is a price: both are unavailable failures, so no rate can divide by them.
#[sqlx::test(migrations = "../../migrations")]
async fn stored_non_positive_prices_read_as_unavailable(pool: PgPool) -> TestResult {
    use dcapal_backend::app::domain::market_quote::FailureKind;
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    seed_market(
        &repo,
        &crypto("btc"),
        &fiat("eur", "Euro"),
        Some(price(1.0, 1)),
    )
    .await?;
    seed_market(
        &repo,
        &crypto("eth"),
        &fiat("eur", "Euro"),
        Some(price(1.0, 1)),
    )
    .await?;
    sqlx::query("UPDATE market_price SET price = CASE WHEN base_asset_id = (SELECT id FROM assets_data WHERE symbol = 'BTC') THEN 0 ELSE -2 END")
        .execute(&pool)
        .await?;

    let quotes = repo
        .find_market_quotes(&[key("btc/eur"), key("eth/eur")])
        .await?;

    for id in ["btc/eur", "eth/eur"] {
        assert_eq!(quotes[&key(id)].price, None, "{id}");
        assert_eq!(
            quotes[&key(id)].failure.as_ref().unwrap().kind,
            FailureKind::Unavailable
        );
    }
    Ok(())
}

/// GIVEN a database that still holds the discovery marker under its legacy CryptoWatch name,
/// WHEN the rename migration runs,
/// THEN discovery reads the same completion time under the new name.
#[sqlx::test(migrations = "../../migrations")]
async fn legacy_discovery_marker_is_renamed_by_the_migration(pool: PgPool) -> TestResult {
    let ts = price(1.0, 7).ts;
    sqlx::query("INSERT INTO worker_marker (name, completed_at) VALUES ('cw-last-fetched', $1)")
        .bind(jiff_sqlx::ToSqlx::to_sqlx(ts))
        .execute(&pool)
        .await?;

    sqlx::raw_sql(include_str!(
        "../../../migrations/20260922000000_rename_discovery_marker.up.sql"
    ))
    .execute(&pool)
    .await?;

    let misc = MiscRepository::new(pool);
    assert_eq!(misc.get_discovery_completed().await?, Some(ts));
    Ok(())
}

/// GIVEN stored markets,
/// WHEN their rows and the schema are inspected,
/// THEN each row carries the v1 market id (base symbol followed by quote symbol, lower-case)
/// and the foreign keys that lead no index have one.
#[sqlx::test(migrations = "../../migrations")]
async fn markets_store_their_v1_id_and_foreign_keys_are_indexed(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    seed_market(&repo, &crypto("btc"), &fiat("eur", "Euro"), None).await?;

    let ids: Vec<String> = sqlx::query_scalar("SELECT market_id FROM market_price")
        .fetch_all(&pool)
        .await?;
    assert_eq!(ids, ["btc/eur"]);

    let indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexname FROM pg_indexes
         WHERE indexname IN ('market_price_quote_asset_id_idx', 'portfolio_asset_assets_data_id_idx',
                             'market_price_provider_market_id_key')
         ORDER BY indexname",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(indexes.len(), 3);
    Ok(())
}

/// GIVEN two different pairs whose concatenated symbols are equal (AB/CD and A/BCD),
/// WHEN both are stored with their own prices,
/// THEN they coexist under distinct market ids and each keeps its price.
#[sqlx::test(migrations = "../../migrations")]
async fn pairs_with_equal_concatenated_symbols_coexist(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    for id in ["ab", "cd", "a", "bcd"] {
        repo.store_asset(&crypto(id)).await?;
    }
    for (base, quote, value) in [("ab", "cd", 10.0), ("a", "bcd", 99.0)] {
        let market = Market::new(
            format!("{base}/{quote}"),
            crypto(base),
            crypto(quote),
            Some(price(value, 1)),
        );
        repo.store_market(&market).await?;
    }

    let rows: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT market_id, price::text FROM market_price ORDER BY market_id")
            .fetch_all(&pool)
            .await?;

    assert_eq!(
        rows,
        [
            ("a/bcd".into(), Some("99".into())),
            ("ab/cd".into(), Some("10".into()))
        ]
    );
    Ok(())
}

/// GIVEN an asset whose symbol contains `/`,
/// WHEN the catalog assets are stored,
/// THEN that asset is skipped and the others are stored.
#[sqlx::test(migrations = "../../migrations")]
async fn assets_with_a_slash_in_their_symbol_are_skipped(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool);

    repo.store_assets(&[crypto("a/b"), crypto("btc")]).await?;

    assert!(repo.find_asset(&"btc".to_string()).await?.is_some());
    assert!(repo.find_asset(&"a/b".to_string()).await?.is_none());
    Ok(())
}

/// Stores the Kraken `ETH/USD` market (price 3000) and, with the same market id, the market of
/// a Yahoo "ETH" equity quoted in USD (price 30).
async fn seed_two_eth_markets(pool: &PgPool, repo: &MarketDataRepository) -> TestResult {
    seed_catalog(repo).await?;
    seed_market(
        repo,
        &crypto("eth"),
        &fiat("usd", "US Dollar"),
        Some(price(3000.0, 1)),
    )
    .await?;
    common::store_listed_asset(pool, "ETH", "USD", Some((30.0, 1_700_000_000))).await;
    Ok(())
}

/// The stored price of the market `eth/usd` of a provider code.
async fn eth_usd_price(pool: &PgPool, provider: i16) -> sqlx::Result<Option<f64>> {
    sqlx::query_scalar(
        "SELECT price::float8 FROM market_price WHERE provider = $1 AND market_id = 'eth/usd'",
    )
    .bind(provider)
    .fetch_one(pool)
    .await
}

/// GIVEN a Kraken `eth/usd` market and a Yahoo `eth/usd` market (an equity named ETH),
/// WHEN a price is upserted for the Kraken key and a failure is recorded for the Yahoo key,
/// THEN each statement touches only the row of its own provider: the Kraken price changes and
/// keeps no error, the Yahoo price is kept and carries the failure.
#[sqlx::test(migrations = "../../migrations")]
async fn price_and_failure_updates_hit_only_the_intended_provider(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    seed_two_eth_markets(&pool, &repo).await?;
    let (kraken, yahoo) = (MarketKey::kraken("eth/usd"), MarketKey::yahoo("eth/usd"));

    repo.upsert_prices(&[update(&kraken, price(3100.0, 5))])
        .await?;
    let failure = dcapal_backend::app::domain::market_quote::PriceFailure::provider_error("503");
    repo.record_price_failures(&[MarketPriceFailure {
        key: &yahoo,
        failure: &failure,
    }])
    .await?;

    assert_eq!(eth_usd_price(&pool, 1).await?, Some(3100.0));
    assert_eq!(eth_usd_price(&pool, 2).await?, Some(30.0));
    let errors: Vec<(i16, Option<String>)> = sqlx::query_as(
        "SELECT provider, last_error FROM market_price WHERE market_id = 'eth/usd' ORDER BY provider",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(errors[0], (1, None));
    assert_eq!(errors[1].0, 2);
    assert!(errors[1].1.as_deref().unwrap().starts_with("providerError"));
    Ok(())
}

/// GIVEN a Kraken `eth/usd` market and a Yahoo `eth/usd` market,
/// WHEN markets and quotes are read by key and the Kraken snapshot reconciles,
/// THEN every lookup answers the market of the requested provider only (the Yahoo listing is
/// not a catalog market), and reconciliation deletes the Kraken market without touching the
/// Yahoo one.
#[sqlx::test(migrations = "../../migrations")]
async fn lookups_and_reconciliation_are_scoped_to_the_provider(pool: PgPool) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    seed_two_eth_markets(&pool, &repo).await?;
    let (kraken, yahoo) = (MarketKey::kraken("eth/usd"), MarketKey::yahoo("eth/usd"));

    assert_eq!(
        repo.find_market(&kraken)
            .await?
            .unwrap()
            .price()
            .unwrap()
            .price,
        3000.0
    );
    assert!(repo.find_market(&yahoo).await?.is_none());
    let found = repo.find_markets(&[yahoo.clone(), kraken.clone()]).await?;
    assert_eq!(
        found.iter().map(Option::is_some).collect::<Vec<_>>(),
        [false, true]
    );
    let quotes = repo
        .find_market_quotes(&[kraken.clone(), yahoo.clone()])
        .await?;
    assert_eq!(quotes.len(), 1);
    assert_eq!(quotes[&kraken].price, Some(3000.0));

    let deleted = repo
        .delete_markets_not_in(&HashSet::from(["btc/usd".to_string()]))
        .await?;
    assert_eq!(deleted, [kraken]);
    assert_eq!(eth_usd_price(&pool, 2).await?, Some(30.0));
    Ok(())
}

/// GIVEN stored markets of every feed in every price state: a fresh crypto price, a crypto
/// market without a price, a crypto price refreshed two hours ago, a crypto price whose last
/// refresh failed and is also two hours old, a fresh FX rate, and a priced and an unpriced
/// listed asset (whose observation time is a year old, as when its stock market is closed),
/// WHEN the stored prices are counted with a one hour threshold,
/// THEN each market is counted once, in its feed, under the first state that applies
/// (unpriced, failing, outdated, ok), and the listed observation time does not make it outdated.
#[sqlx::test(migrations = "../../migrations")]
async fn stored_prices_are_counted_once_by_feed_and_state(pool: PgPool) -> TestResult {
    use dcapal_backend::app::infra::stats::{PriceFeed, PriceState};
    let repo = MarketDataRepository::new(pool.clone());
    seed_catalog(&repo).await?;
    repo.store_asset(&crypto("ltc")).await?;
    repo.store_asset(&crypto("xrp")).await?;
    let eur = fiat("eur", "Euro");
    seed_market(&repo, &crypto("btc"), &eur, Some(price(1.0, 0))).await?;
    seed_market(&repo, &crypto("eth"), &eur, None).await?;
    seed_market(&repo, &crypto("ltc"), &eur, Some(price(1.0, 0))).await?;
    seed_market(&repo, &crypto("xrp"), &eur, Some(price(1.0, 0))).await?;
    seed_market(&repo, &fiat("usd", "US Dollar"), &eur, Some(price(1.0, 0))).await?;
    common::store_listed_asset(&pool, "AAPL", "USD", Some((190.0, 1_700_000_000))).await;
    common::store_listed_asset(&pool, "NEW", "USD", None).await;
    sqlx::query(
        "UPDATE market_price SET fetched_at = NOW() - INTERVAL '2 hours'
         WHERE market_id IN ('ltc/eur', 'xrp/eur')",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "UPDATE market_price SET last_error = 'providerError: HTTP 503', last_error_at = NOW()
         WHERE market_id = 'xrp/eur'",
    )
    .execute(&pool)
    .await?;
    sqlx::query("UPDATE market_price SET fetched_at = NOW() WHERE market_id IN ('btc/eur', 'usd/eur', 'aapl/usd')")
        .execute(&pool)
        .await?;

    let counts = repo
        .count_stored_prices(std::time::Duration::from_secs(3600))
        .await?;

    let mut counted = counts
        .iter()
        .map(|c| (c.feed, c.state, c.count))
        .collect::<Vec<_>>();
    counted.sort_by_key(|(feed, state, _)| (<&str>::from(*feed), <&str>::from(*state)));
    assert_eq!(
        counted,
        vec![
            (PriceFeed::Crypto, PriceState::Failing, 1),
            (PriceFeed::Crypto, PriceState::Ok, 1),
            (PriceFeed::Crypto, PriceState::Outdated, 1),
            (PriceFeed::Crypto, PriceState::Unpriced, 1),
            (PriceFeed::Fx, PriceState::Ok, 1),
            (PriceFeed::Listed, PriceState::Ok, 1),
            (PriceFeed::Listed, PriceState::Unpriced, 1),
        ]
    );
    Ok(())
}
