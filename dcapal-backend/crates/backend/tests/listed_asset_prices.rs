//! Stored prices of Yahoo listed assets (equities, funds, ETFs): their markets next to the
//! catalog markets, onboarding of the first price, and the price worker's Yahoo pass, run
//! against the test database and local fakes that stand in for Yahoo.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use dcapal_backend::{
    app::{
        domain::{
            asset::AssetRef,
            entity::{Asset, Crypto, Fiat, Market, MarketKey, Price},
            market_quote::{QuoteSource, QuoteStatus},
            portfolio::Provider,
        },
        services::market_data::MarketDataService,
        workers::price_updater::update_listed_prices,
    },
    ports::outbound::{adapter::YahooProvider, repository::market_data::MarketDataRepository},
};
use jiff::Timestamp;
use serde_json::json;
use sqlx::PgPool;

mod common;

use common::{FakeProvider, ProviderUrls, Reply, bearer_token, serve, store_listed_asset};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const OBSERVED: i64 = 1_700_000_000;

fn chart_reply(currency: &str, price: f64) -> Reply {
    Reply::ok(format!(
        r#"{{"chart":{{"result":[{{"meta":{{"currency":"{currency}","regularMarketPrice":{price},"regularMarketTime":{OBSERVED},"longName":"Listed","instrumentType":"EQUITY"}}}}],"error":null}}}}"#
    ))
}

fn yahoo_provider(fake: &FakeProvider) -> YahooProvider {
    common::install_crypto_provider();
    YahooProvider::new(rquest::Client::new()).with_base_url(&fake.base_url())
}

/// The stored price, observation time and failure text of a Yahoo market.
async fn stored_price_row(pool: &PgPool, id: &str) -> (Option<f64>, Option<i64>, Option<String>) {
    sqlx::query_as::<_, (Option<f64>, Option<i64>, Option<String>)>(
        "SELECT price::float8, EXTRACT(EPOCH FROM observed_at)::bigint, last_error
         FROM market_price WHERE provider = 2 AND market_id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// GIVEN a Kraken `ETH/EUR` market, a Kraken `ETH/USD` market and the markets of a Yahoo "ETH"
/// equity quoted in USD (the same market id as the Kraken one) and a London listing in pence,
/// WHEN the Kraken snapshot reconciles the markets and the catalog markets are loaded,
/// THEN only the Kraken markets outside the snapshot are deleted, both ETH assets and both
/// `eth/usd` markets coexisted under their own provider, the Yahoo markets survive, and the
/// catalog readers never return the Yahoo equities.
#[sqlx::test(migrations = "../../migrations")]
async fn reconciliation_keeps_listed_markets_and_both_eth_assets_coexist(
    pool: PgPool,
) -> TestResult {
    let repo = MarketDataRepository::new(pool.clone());
    let (eth, btc, eur, usd) = (
        Asset::Crypto(Crypto::new_with_id("eth".into())),
        Asset::Crypto(Crypto::new_with_id("btc".into())),
        Asset::Fiat(Fiat::new("eur".into(), "Euro".into())),
        Asset::Fiat(Fiat::new("usd".into(), "US Dollar".into())),
    );
    for asset in [&eth, &btc, &eur, &usd] {
        repo.store_asset(asset).await?;
    }
    let price = Some(Price::new(1.0, Timestamp::from_second(OBSERVED)?));
    for (base, quote) in [(&eth, &eur), (&btc, &eur), (&eth, &usd)] {
        let id = format!("{}/{}", base.id(), quote.id());
        repo.store_market(&Market::new(id, base.clone(), quote.clone(), price))
            .await?;
    }
    store_listed_asset(&pool, "ETH", "USD", Some((30.0, OBSERVED))).await;
    store_listed_asset(&pool, "VOD.L", "GBp", Some((71.5, OBSERVED))).await;
    let both: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM market_price WHERE market_id = 'eth/usd'")
            .fetch_one(&pool)
            .await?;
    assert_eq!(both, 2);

    let deleted = repo
        .delete_markets_not_in(&HashSet::from(["btc/eur".to_string()]))
        .await?;

    assert_eq!(
        deleted
            .iter()
            .map(|key| (key.provider, key.id.as_str()))
            .collect::<HashSet<_>>(),
        HashSet::from([(Provider::Kraken, "eth/eur"), (Provider::Kraken, "eth/usd")])
    );
    // The Kraken `eth/usd` went with the snapshot; the Yahoo `eth/usd` is another market.
    let rows: Vec<(i16, String)> =
        sqlx::query_as("SELECT provider, market_id FROM market_price ORDER BY provider, market_id")
            .fetch_all(&pool)
            .await?;
    assert_eq!(
        rows,
        [
            (1, "btc/eur".to_string()),
            (2, "eth/usd".to_string()),
            (2, "vod.l/gbp".to_string())
        ]
    );
    let eth_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assets_data WHERE symbol = 'ETH'")
        .fetch_one(&pool)
        .await?;
    assert_eq!(eth_rows, 2);
    let catalog = repo.load_markets().await?;
    assert_eq!(catalog.len(), 1);
    assert!(
        repo.find_market(&MarketKey::yahoo("eth/usd"))
            .await?
            .is_none()
    );
    assert!(
        repo.find_market(&MarketKey::kraken("btc/eur"))
            .await?
            .is_some()
    );
    assert_eq!(repo.load_listed_markets().await?.len(), 2);
    Ok(())
}

/// GIVEN a listed asset with a stored price,
/// WHEN onboarding stores the same asset again with an older and then a newer first price,
/// THEN the older observation never replaces the stored one and the newer one does.
#[sqlx::test(migrations = "../../migrations")]
async fn a_first_price_never_replaces_a_fresher_stored_price(pool: PgPool) {
    store_listed_asset(&pool, "AAPL", "USD", Some((100.0, OBSERVED))).await;

    store_listed_asset(&pool, "AAPL", "USD", Some((90.0, OBSERVED - 60))).await;
    assert_eq!(stored_price_row(&pool, "aapl/usd").await.0, Some(100.0));

    store_listed_asset(&pool, "AAPL", "USD", Some((110.0, OBSERVED + 60))).await;
    assert_eq!(stored_price_row(&pool, "aapl/usd").await.0, Some(110.0));
}

/// GIVEN a Yahoo fake that lists a new London equity in pence with a live price,
/// WHEN a document holding it is imported,
/// THEN onboarding creates its GBP quote-currency row and its market (natural id) with
/// the first price taken from the lookup response, normalized to pounds with Yahoo's
/// observation time, and the import needs no manual price.
#[sqlx::test(migrations = "../../migrations")]
async fn onboarding_stores_the_first_price_from_the_lookup_response(pool: PgPool) {
    let fake = FakeProvider::start(|target| {
        if target.contains("/chart/VOD.L?") {
            chart_reply("GBp", 71.5)
        } else {
            Reply::status(404, "{}")
        }
    })
    .await;
    common::install_crypto_provider();
    let addr = serve(
        &pool,
        ProviderUrls {
            yahoo: Some(fake.base_url()),
            kraken: None,
        },
    )
    .await;
    let client = reqwest::Client::new();
    let document = json!({"name": "Shared", "quoteCcy": "gbp", "assets": [{
        "symbol": "VOD.L", "name": "Vodafone", "aclass": "EQUITY", "baseCcy": "GBP",
        "price": "0.1", "qty": "1", "targetWeight": "100", "provider": "YF"
    }]});
    let stored_import: serde_json::Value = client
        .post(format!("http://{addr}/import/portfolio"))
        .bearer_auth(bearer_token())
        .json(&document)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let response = client
        .post(format!("http://{addr}/v2/portfolios/import"))
        .bearer_auth(bearer_token())
        .json(&json!({"importId": stored_import["id"]}))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status().as_u16(), 201);
    let (price, observed, error) = stored_price_row(&pool, "vod.l/gbp").await;
    assert_eq!(
        (price, observed, error),
        (Some(0.715), Some(OBSERVED), None)
    );
    let quote_assets: Vec<String> =
        sqlx::query_scalar("SELECT symbol FROM assets_data WHERE provider = 2 AND asset_class = 3")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(quote_assets, ["GBP"]);
    // The asset was looked up once and its price was never requested separately.
    assert_eq!(fake.requests().len(), 1, "{:?}", fake.requests());
}

/// GIVEN stored listed assets (a London listing in pence, a US stock, one whose Yahoo request
/// fails, one whose currency Yahoo now spells differently, and one stored without a market),
/// and cached quotes of two of them,
/// WHEN the price worker's Yahoo pass runs,
/// THEN prices are stored with Yahoo's observation time and pence become pounds, a failure and
/// a currency change keep the last price and record why, the missing market is created and
/// priced, and the cached quotes show the results in place: they stay cached (a changed
/// database row is not read) instead of being invalidated.
#[sqlx::test(migrations = "../../migrations")]
async fn the_worker_refreshes_listed_prices_and_updates_the_cache_in_place(
    pool: PgPool,
) -> TestResult {
    store_listed_asset(&pool, "VOD.L", "GBp", None).await;
    store_listed_asset(&pool, "AAPL", "USD", None).await;
    store_listed_asset(&pool, "BAD", "EUR", Some((10.0, OBSERVED - 600))).await;
    store_listed_asset(&pool, "MOVED", "EUR", Some((5.0, OBSERVED - 600))).await;
    // Stored by a path that skips onboarding (v1 synchronization): no market yet.
    {
        use dcapal_backend::{
            app::domain::{asset::ResolvedAsset, portfolio::AssetClass},
            ports::outbound::repository::{asset::AssetDirectory, postgres::SqlxAssetDirectory},
        };
        SqlxAssetDirectory::new(pool.clone())
            .upsert_resolved(&[ResolvedAsset {
                provider: Provider::YF,
                symbol: "LATE".into(),
                name: "Late".into(),
                currency: "USD".into(),
                asset_class: AssetClass::Equity,
            }])
            .await?;
    }
    let fake = FakeProvider::start(|target| {
        if target.contains("/chart/VOD.L?") {
            chart_reply("GBp", 1234.0)
        } else if target.contains("/chart/AAPL?") {
            chart_reply("USD", 190.5)
        } else if target.contains("/chart/LATE?") {
            chart_reply("USD", 7.0)
        } else if target.contains("/chart/MOVED?") {
            chart_reply("USD", 9.0)
        } else {
            Reply::status(503, "down")
        }
    })
    .await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());
    let refs = [
        AssetRef::new(Provider::YF, "AAPL"),
        AssetRef::new(Provider::YF, "BAD"),
    ];
    let before = service.current_prices(&refs).await?;
    assert_eq!(before[0].status, QuoteStatus::Pending);
    assert_eq!(before[1].price, Some(10.0));

    update_listed_prices(&repo, &service, &yahoo_provider(&fake), Duration::ZERO).await?;

    assert_eq!(
        stored_price_row(&pool, "vod.l/gbp").await,
        (Some(1234.0 / 100.0), Some(OBSERVED), None)
    );
    assert_eq!(stored_price_row(&pool, "aapl/usd").await.0, Some(190.5));
    assert_eq!(stored_price_row(&pool, "late/usd").await.0, Some(7.0));
    let (price, observed, error) = stored_price_row(&pool, "bad/eur").await;
    assert_eq!((price, observed), (Some(10.0), Some(OBSERVED - 600)));
    assert!(error.unwrap().starts_with("providerError: "));
    let (price, _, error) = stored_price_row(&pool, "moved/eur").await;
    assert_eq!(price, Some(5.0));
    assert!(error.unwrap().starts_with("malformed: "));

    // A changed row is not read: the cached entries were updated in place.
    sqlx::query("UPDATE market_price SET price = 1 WHERE market_id IN ('aapl/usd', 'bad/eur')")
        .execute(&pool)
        .await?;
    let after = service.current_prices(&refs).await?;
    assert_eq!(after[0].price, Some(190.5));
    assert_eq!(after[0].source, Some(QuoteSource::Provider));
    assert_eq!(after[0].observed_at.map(|t| t.as_second()), Some(OBSERVED));
    assert_eq!(after[1].price, Some(10.0));
    assert_eq!(after[1].source, Some(QuoteSource::LastKnown));
    assert!(after[1].failure.is_some());
    Ok(())
}

/// GIVEN four stored listed assets and a pass paced 150 ms apart,
/// WHEN the worker's Yahoo pass runs while a user-facing search is proxied to the same
/// Yahoo provider,
/// THEN the four quote requests arrive one at a time, no closer than the pacing, all four
/// prices are stored, and the search, which is rejected instead of waiting when the shared
/// limiter is saturated, is not rejected because the pass leaves its budget free.
#[sqlx::test(migrations = "../../migrations")]
async fn the_listed_pass_is_paced_and_leaves_user_facing_calls_admitted(
    pool: PgPool,
) -> TestResult {
    const PACING: Duration = Duration::from_millis(150);
    for symbol in ["AAA", "BBB", "CCC", "DDD"] {
        store_listed_asset(&pool, symbol, "USD", None).await;
    }
    let chart_times = Arc::new(Mutex::new(Vec::<Instant>::new()));
    let recorded = chart_times.clone();
    let fake = FakeProvider::start(move |target| {
        if target.contains("/chart/") {
            recorded.lock().unwrap().push(Instant::now());
            chart_reply("USD", 1.0)
        } else {
            Reply::ok(r#"{"quotes":[]}"#)
        }
    })
    .await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());
    let yahoo = yahoo_provider(&fake);

    let pass = update_listed_prices(&repo, &service, &yahoo, PACING);
    let searches = async {
        let mut statuses = Vec::new();
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            statuses.push(yahoo.search("apple".into()).await.status().as_u16());
        }
        statuses
    };
    let (result, statuses) = tokio::join!(pass, searches);
    result?;

    assert!(statuses.iter().all(|status| *status != 429), "{statuses:?}");
    let times = chart_times.lock().unwrap().clone();
    assert_eq!(times.len(), 4);
    for pair in times.windows(2) {
        assert!(
            pair[1] - pair[0] >= PACING,
            "requests closer than the pacing"
        );
    }
    for id in ["aaa/usd", "bbb/usd", "ccc/usd", "ddd/usd"] {
        assert_eq!(stored_price_row(&pool, id).await.0, Some(1.0));
    }
    Ok(())
}
