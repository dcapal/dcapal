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
        workers::price_updater::{ListedPassOutcome, ListedPassPolicy, update_listed_prices},
    },
    ports::outbound::{adapter::YahooProvider, repository::market_data::MarketDataRepository},
};
use jiff::Timestamp;
use serde_json::json;
use sqlx::PgPool;

mod common;

use common::{FakeProvider, ProviderUrls, Reply, bearer_token, serve, store_listed_asset};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const OBSERVED_AT: i64 = 1_700_000_000;

fn chart_reply(currency: &str, price: f64) -> Reply {
    Reply::ok(format!(
        r#"{{"chart":{{"result":[{{"meta":{{"currency":"{currency}","regularMarketPrice":{price},"regularMarketTime":{OBSERVED_AT},"longName":"Listed","instrumentType":"EQUITY"}}}}],"error":null}}}}"#
    ))
}

/// The production policy with the given pacing, so tests do not wait.
fn policy(pacing: Duration) -> ListedPassPolicy {
    ListedPassPolicy {
        pacing,
        ..ListedPassPolicy::PRODUCTION
    }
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
    let price = Some(Price::new(1.0, Timestamp::from_second(OBSERVED_AT)?));
    for (base, quote) in [(&eth, &eur), (&btc, &eur), (&eth, &usd)] {
        let id = format!("{}/{}", base.id(), quote.id());
        repo.store_market(&Market::new(id, base.clone(), quote.clone(), price))
            .await?;
    }
    store_listed_asset(&pool, "ETH", "USD", Some((30.0, OBSERVED_AT))).await;
    store_listed_asset(&pool, "VOD.L", "GBp", Some((71.5, OBSERVED_AT))).await;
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
    assert_eq!(repo.load_listed_markets(Duration::ZERO).await?.len(), 2);
    Ok(())
}

/// GIVEN a listed asset with a stored price,
/// WHEN onboarding stores the same asset again with an older and then a newer first price,
/// THEN the older observation never replaces the stored one and the newer one does.
#[sqlx::test(migrations = "../../migrations")]
async fn a_first_price_never_replaces_a_fresher_stored_price(pool: PgPool) {
    store_listed_asset(&pool, "AAPL", "USD", Some((100.0, OBSERVED_AT))).await;

    store_listed_asset(&pool, "AAPL", "USD", Some((90.0, OBSERVED_AT - 60))).await;
    assert_eq!(stored_price_row(&pool, "aapl/usd").await.0, Some(100.0));

    store_listed_asset(&pool, "AAPL", "USD", Some((110.0, OBSERVED_AT + 60))).await;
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
        (Some(0.715), Some(OBSERVED_AT), None)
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
/// fails, one with a provider-confirmed currency Yahoo now spells differently, and one stored without a market),
/// and cached quotes of two of them,
/// WHEN the price worker's Yahoo pass runs,
/// THEN prices are stored with Yahoo's observation time and pence become pounds, a failure and
/// a mismatch with a provider-confirmed currency keep the last price and record why, the missing market is created and
/// priced, and the cached quotes show the results in place: they stay cached (a changed
/// database row is not read) instead of being invalidated.
#[sqlx::test(migrations = "../../migrations")]
async fn the_worker_refreshes_listed_prices_and_updates_the_cache_in_place(
    pool: PgPool,
) -> TestResult {
    store_listed_asset(&pool, "VOD.L", "GBp", None).await;
    store_listed_asset(&pool, "AAPL", "USD", None).await;
    store_listed_asset(&pool, "BAD", "EUR", Some((10.0, OBSERVED_AT - 600))).await;
    store_listed_asset(&pool, "MOVED", "EUR", Some((5.0, OBSERVED_AT - 600))).await;
    // Yahoo itself vouched for this currency, so a mismatch is not corrected.
    sqlx::query("UPDATE assets_data SET metadata_source = 1 WHERE symbol = 'MOVED'")
        .execute(&pool)
        .await?;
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

    update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    assert_eq!(
        stored_price_row(&pool, "vod.l/gbp").await,
        (Some(1234.0 / 100.0), Some(OBSERVED_AT), None)
    );
    assert_eq!(stored_price_row(&pool, "aapl/usd").await.0, Some(190.5));
    assert_eq!(stored_price_row(&pool, "late/usd").await.0, Some(7.0));
    let (price, observed, error) = stored_price_row(&pool, "bad/eur").await;
    assert_eq!((price, observed), (Some(10.0), Some(OBSERVED_AT - 600)));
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
    assert_eq!(
        after[0].observed_at.map(|t| t.as_second()),
        Some(OBSERVED_AT)
    );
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

    let pass = update_listed_prices(&repo, &service, &yahoo, policy(PACING));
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

/// The symbols of the chart requests received by a fake Yahoo, in order.
fn requested_symbols(fake: &FakeProvider) -> Vec<String> {
    fake.requests()
        .iter()
        .filter_map(|target| target.split("/chart/").nth(1))
        .filter_map(|rest| rest.split('?').next())
        .map(str::to_string)
        .collect()
}

/// A fake Yahoo that fails `failing` symbols with `status` and prices the others.
async fn yahoo_failing(failing: &'static [&'static str], status: u16) -> FakeProvider {
    FakeProvider::start(move |target| {
        if failing
            .iter()
            .any(|s| target.contains(&format!("/chart/{s}?")))
        {
            Reply::status(status, "no")
        } else {
            chart_reply("USD", 1.0)
        }
    })
    .await
}

/// GIVEN twelve stored listed assets and a Yahoo that refuses every request with HTTP 503,
/// WHEN the listed pass runs,
/// THEN it gives up after ten consecutive provider errors without asking about the other
/// two, records the ten failures, and reports that it gave up so the worker backs off.
#[sqlx::test(migrations = "../../migrations")]
async fn the_pass_gives_up_after_ten_consecutive_provider_errors(pool: PgPool) -> TestResult {
    let symbols = (0..12).map(|i| format!("S{i:02}")).collect::<Vec<_>>();
    for symbol in &symbols {
        store_listed_asset(&pool, symbol, "USD", None).await;
    }
    let fake = FakeProvider::start(|_| Reply::status(503, "down")).await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());

    let outcome = update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    assert_eq!(outcome, ListedPassOutcome::GaveUp);
    assert_eq!(requested_symbols(&fake).len(), 10);
    let failed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM market_price WHERE provider = 2 AND last_error LIKE 'providerError: %'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(failed, 10);
    Ok(())
}

/// GIVEN listed assets where nine provider errors, a successful price, five unknown
/// symbols (HTTP 404) and nine more provider errors follow one another,
/// WHEN the listed pass runs,
/// THEN it asks about all of them and completes: only an unbroken run of ten provider
/// errors makes it give up, and neither a success nor an `unavailable` answer continues a run.
#[sqlx::test(migrations = "../../migrations")]
async fn only_an_unbroken_run_of_provider_errors_ends_the_pass(pool: PgPool) -> TestResult {
    // Listings are asked about in the order of their market ids.
    let mut symbols = (0..9).map(|i| format!("A{i}")).collect::<Vec<_>>();
    symbols.push("B0".into());
    symbols.extend((0..5).map(|i| format!("C{i}")));
    symbols.extend((0..9).map(|i| format!("D{i}")));
    for symbol in &symbols {
        store_listed_asset(&pool, symbol, "USD", None).await;
    }
    let fake = FakeProvider::start(|target| {
        if target.contains("/chart/A") || target.contains("/chart/D") {
            Reply::status(429, "slow down")
        } else if target.contains("/chart/C") {
            Reply::status(404, "unknown")
        } else {
            chart_reply("USD", 1.0)
        }
    })
    .await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());

    let outcome = update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    assert_eq!(outcome, ListedPassOutcome::Completed);
    assert_eq!(requested_symbols(&fake).len(), symbols.len());
    Ok(())
}

/// GIVEN four listed assets: one refreshed three days ago, one never refreshed, one
/// refreshed a day ago, and one refreshed five days ago whose latest refresh failed a minute ago,
/// WHEN the listed pass runs,
/// THEN the never refreshed one is asked about first, then the stalest, then the
/// most recent, and the one that just failed goes last, so neither an aborted pass nor a
/// listing that keeps failing starves the rest.
#[sqlx::test(migrations = "../../migrations")]
async fn listings_are_refreshed_stalest_first(pool: PgPool) -> TestResult {
    for symbol in ["OLD", "NEVER", "RECENT", "FAILING"] {
        store_listed_asset(&pool, symbol, "USD", None).await;
    }
    sqlx::query(
        "UPDATE market_price SET fetched_at = NOW() - u.age * INTERVAL '1 day',
                last_error_at = u.failed_at
         FROM (VALUES ('old/usd', 3, NULL::timestamptz), ('recent/usd', 1, NULL),
                      ('failing/usd', 5, NOW() - INTERVAL '1 minute')) AS u(id, age, failed_at)
         WHERE provider = 2 AND market_id = u.id",
    )
    .execute(&pool)
    .await?;
    let fake = yahoo_failing(&[], 500).await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());

    update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    assert_eq!(
        requested_symbols(&fake),
        ["NEVER", "OLD", "RECENT", "FAILING"]
    );
    Ok(())
}

/// GIVEN thirty listings whose last refresh failed with a provider error an hour ago, and
/// three healthy listings refreshed ten minutes ago, with a Yahoo that refuses the failing ones,
/// WHEN the listed pass runs,
/// THEN the healthy listings are asked about and refreshed first, and the pass then reaches
/// all the failing ones and completes: Yahoo answered the healthy ones, so the errors of
/// listings that already failed do not count toward giving up.
#[sqlx::test(migrations = "../../migrations")]
async fn failing_listings_do_not_delay_healthy_ones(pool: PgPool) -> TestResult {
    for i in 0..30 {
        store_listed_asset(&pool, &format!("BAD{i:02}"), "USD", None).await;
    }
    for symbol in ["GOOD0", "GOOD1", "GOOD2"] {
        store_listed_asset(&pool, symbol, "USD", Some((1.0, OBSERVED_AT - 600))).await;
    }
    sqlx::query(
        "UPDATE market_price
         SET last_error = 'providerError: HTTP 503', last_error_at = NOW() - INTERVAL '1 hour'
         WHERE provider = 2 AND market_id LIKE 'bad%'",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "UPDATE market_price SET fetched_at = NOW() - INTERVAL '10 minutes'
         WHERE provider = 2 AND market_id LIKE 'good%'",
    )
    .execute(&pool)
    .await?;
    let fake = FakeProvider::start(|target| {
        if target.contains("/chart/BAD") {
            Reply::status(503, "down")
        } else {
            chart_reply("USD", 2.0)
        }
    })
    .await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());

    let outcome = update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    assert_eq!(outcome, ListedPassOutcome::Completed);
    let asked = requested_symbols(&fake);
    assert_eq!(&asked[..3], ["GOOD0", "GOOD1", "GOOD2"]);
    assert_eq!(asked.len(), 33);
    for symbol in ["good0", "good1", "good2"] {
        let (price, _, error) = stored_price_row(&pool, &format!("{symbol}/usd")).await;
        assert_eq!((price, error), (Some(2.0), None), "{symbol}");
    }
    Ok(())
}

/// GIVEN twelve listings that all already have a recorded provider error, and a Yahoo that
/// refuses every request with HTTP 503,
/// WHEN the listed pass runs,
/// THEN no listing was priced, so every error counts: the pass gives up after ten requests
/// and reports it, as for any outage.
#[sqlx::test(migrations = "../../migrations")]
async fn an_outage_still_ends_the_pass_when_every_listing_already_failed(
    pool: PgPool,
) -> TestResult {
    for i in 0..12 {
        store_listed_asset(&pool, &format!("S{i:02}"), "USD", None).await;
    }
    sqlx::query(
        "UPDATE market_price
         SET last_error = 'providerError: HTTP 503', last_error_at = NOW() - INTERVAL '1 hour'
         WHERE provider = 2",
    )
    .execute(&pool)
    .await?;
    let fake = FakeProvider::start(|_| Reply::status(503, "down")).await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());

    let outcome = update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    assert_eq!(outcome, ListedPassOutcome::GaveUp);
    assert_eq!(requested_symbols(&fake).len(), 10);
    Ok(())
}

/// GIVEN listings whose last failure was `unavailable` an hour ago and 25 hours ago, one
/// whose last failure was a provider error a minute ago, and one that never failed,
/// WHEN the listed pass runs,
/// THEN Yahoo is not asked about the first, but is about the other three: an unknown symbol
/// is retried once a day, an outage is retried at once.
#[sqlx::test(migrations = "../../migrations")]
async fn unavailable_listings_are_skipped_for_a_day(pool: PgPool) -> TestResult {
    for symbol in ["RECENTGONE", "OLDGONE", "OUTAGE", "FINE"] {
        store_listed_asset(&pool, symbol, "USD", None).await;
    }
    sqlx::query(
        "UPDATE market_price SET last_error = u.error, last_error_at = NOW() - u.age
         FROM (VALUES ('recentgone/usd', 'unavailable: Yahoo does not list the symbol', INTERVAL '1 hour'),
                      ('oldgone/usd', 'unavailable: Yahoo does not list the symbol', INTERVAL '25 hours'),
                      ('outage/usd', 'providerError: HTTP 503', INTERVAL '1 minute'))
              AS u(id, error, age)
         WHERE provider = 2 AND market_id = u.id",
    )
    .execute(&pool)
    .await?;
    let fake = yahoo_failing(&[], 500).await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());

    update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    let mut asked = requested_symbols(&fake);
    asked.sort();
    assert_eq!(asked, ["FINE", "OLDGONE", "OUTAGE"]);
    Ok(())
}

/// GIVEN two client-supplied listed assets stored in EUR, one that Yahoo quotes in USD and
/// one it quotes in pence (`GBp`), a cached quote of the first, and a third asset whose
/// provider-confirmed EUR currency Yahoo also disputes,
/// WHEN the listed pass runs,
/// THEN the client-supplied currencies become USD and GBP, each asset has one market in the
/// new currency holding the fetched price (pence as pounds) and none in EUR, the cached quote
/// shows the new price instead of the old market's, and the confirmed asset keeps its
/// currency, market and last price and records the mismatch.
#[sqlx::test(migrations = "../../migrations")]
async fn a_client_supplied_currency_is_corrected_and_a_confirmed_one_is_not(
    pool: PgPool,
) -> TestResult {
    store_listed_asset(&pool, "WRONG", "EUR", Some((5.0, OBSERVED_AT - 600))).await;
    store_listed_asset(&pool, "PENCE", "EUR", Some((6.0, OBSERVED_AT - 600))).await;
    store_listed_asset(&pool, "SURE", "EUR", Some((7.0, OBSERVED_AT - 600))).await;
    sqlx::query(
        "UPDATE assets_data SET metadata_source = CASE WHEN symbol = 'SURE' THEN 1 ELSE 0 END",
    )
    .execute(&pool)
    .await?;
    let fake = FakeProvider::start(|target| {
        if target.contains("/chart/WRONG?") {
            chart_reply("USD", 9.0)
        } else if target.contains("/chart/PENCE?") {
            chart_reply("GBp", 1234.0)
        } else {
            chart_reply("USD", 3.0)
        }
    })
    .await;
    let repo = Arc::new(MarketDataRepository::new(pool.clone()));
    let service = MarketDataService::new(repo.clone());
    let refs = [AssetRef::new(Provider::YF, "WRONG")];
    assert_eq!(service.current_prices(&refs).await?[0].price, Some(5.0));

    update_listed_prices(
        &repo,
        &service,
        &yahoo_provider(&fake),
        policy(Duration::ZERO),
    )
    .await?;

    let currencies: Vec<(String, String)> = sqlx::query_as(
        "SELECT symbol, currency FROM assets_data WHERE asset_class <> 3 ORDER BY symbol",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        currencies,
        [
            ("PENCE".into(), "GBP".into()),
            ("SURE".into(), "EUR".into()),
            ("WRONG".into(), "USD".into()),
        ]
    );
    let markets: Vec<String> = sqlx::query_scalar(
        "SELECT market_id FROM market_price WHERE provider = 2 ORDER BY market_id",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(markets, ["pence/gbp", "sure/eur", "wrong/usd"]);
    assert_eq!(stored_price_row(&pool, "wrong/usd").await.0, Some(9.0));
    assert_eq!(stored_price_row(&pool, "pence/gbp").await.0, Some(12.34));
    let (price, _, error) = stored_price_row(&pool, "sure/eur").await;
    assert_eq!(price, Some(7.0));
    assert!(error.unwrap().starts_with("malformed: "));
    assert_eq!(service.current_prices(&refs).await?[0].price, Some(9.0));
    Ok(())
}
