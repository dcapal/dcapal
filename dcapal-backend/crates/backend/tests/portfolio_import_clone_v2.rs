//! REST contract tests of `POST /v2/portfolios/import` and `POST /v2/portfolios/{id}/clone`,
//! run against a real server, the test database and a local fake that stands in for Yahoo.
//!
//! Every failure scenario also asserts that no Portfolio data was stored.

use std::net::SocketAddr;

use jiff::Timestamp;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

mod common;

use common::{FakeProvider, ProviderUrls, Reply, bearer_token, serve};

/// A response reduced to what the contract tests assert on.
struct Answer {
    status: u16,
    body: Value,
}

async fn post(addr: SocketAddr, path: &str, body: Value) -> Answer {
    let response = reqwest::Client::new()
        .post(format!("http://{addr}{path}"))
        .bearer_auth(bearer_token())
        .json(&body)
        .send()
        .await
        .unwrap();
    Answer {
        status: response.status().as_u16(),
        body: response.json().await.unwrap_or(Value::Null),
    }
}

/// The chart reply of a Yahoo symbol: its metadata and, when given, its live price.
fn chart_reply(name: &str, class: &str, price: Option<f64>) -> Reply {
    let price = price.map_or(String::new(), |price| {
        format!(r#","regularMarketPrice":{price},"regularMarketTime":1700000000"#)
    });
    Reply::ok(format!(
        r#"{{"chart":{{"result":[{{"meta":{{"currency":"EUR","longName":"{name}","instrumentType":"{class}"{price}}}}}],"error":null}}}}"#
    ))
}

/// A Yahoo fake that lists `VWCE` and `AGGH` with live prices, `NOPRICE` without one,
/// and does not know any other symbol.
async fn fake_yahoo() -> FakeProvider {
    FakeProvider::start(|target| {
        if target.contains("/chart/VWCE?") {
            chart_reply("Vanguard FTSE All-World", "ETF", Some(120.5))
        } else if target.contains("/chart/AGGH?") {
            chart_reply("iShares Global Aggregate Bond", "ETF", Some(5.1))
        } else if target.contains("/chart/NOPRICE?") {
            chart_reply("Unpriced fund", "ETF", None)
        } else {
            Reply::status(404, "{}")
        }
    })
    .await
}

async fn serve_with_yahoo(pool: &PgPool, yahoo: &FakeProvider) -> SocketAddr {
    common::install_crypto_provider();
    serve(
        pool,
        ProviderUrls {
            yahoo: Some(yahoo.base_url()),
            kraken: None,
        },
    )
    .await
}

fn imported_asset(symbol: &str, qty: &str, price: &str, target: &str) -> Value {
    json!({
        "symbol": symbol, "name": symbol, "aclass": "EQUITY", "baseCcy": "EUR",
        "price": price, "qty": qty, "targetWeight": target, "provider": "YF"
    })
}

/// Stores `document` as an Imported portfolio through the public endpoint and returns its id.
async fn store_import(addr: SocketAddr, document: Value) -> String {
    let answer = post(addr, "/import/portfolio", document).await;
    assert_eq!(answer.status, 201, "{}", answer.body);
    answer.body["id"].as_str().unwrap().to_string()
}

/// Stores `document` directly, bypassing the schema check of the public endpoint,
/// to model documents that are schema-valid but not importable or hand-edited.
async fn store_raw_import(pool: &PgPool, document: Value, expires_in_secs: i64) -> String {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO imported_portfolio (id, payload, expires_at)
         VALUES ($1, $2, NOW() + make_interval(secs => $3))",
    )
    .bind(id)
    .bind(document)
    .bind(expires_in_secs as f64)
    .execute(pool)
    .await
    .unwrap();
    id.simple().to_string()
}

fn import_document(assets: Vec<Value>) -> Value {
    json!({"name": "Shared", "quoteCcy": "eur", "assets": assets})
}

/// Counts the stored Portfolio rows: Portfolios, Portfolio Assets and their allocations.
async fn row_counts(pool: &PgPool) -> (i64, i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM portfolios),
                (SELECT COUNT(*) FROM portfolio_asset),
                (SELECT COUNT(*) FROM portfolio_asset_allocation)",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

fn import_request(id: &str) -> Value {
    json!({"importId": id})
}

/// GIVEN a valid normalized document with a supported asset and one of an unsupported provider,
/// WHEN it is imported twice,
/// THEN each import answers 201 with a new Portfolio identity, the unsupported asset is filtered,
/// the document's values are kept, and the Portfolio is stored.
#[sqlx::test(migrations = "../../migrations")]
async fn imports_a_valid_document_as_a_new_portfolio(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let mut unsupported = imported_asset("SPY", "1", "10", "10");
    unsupported["provider"] = json!("IBKR");
    let mut vwce = imported_asset("vwce", "2.5", "100.5", "90");
    vwce["fees"] = json!({"feeStructure": {"type": "fixed", "feeAmount": "2.95"}});
    let import_id = store_import(addr, import_document(vec![vwce, unsupported])).await;

    let first = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;
    let second = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!((first.status, second.status), (201, 201), "{}", first.body);
    assert_ne!(first.body["id"], second.body["id"]);
    let portfolio = &first.body;
    Uuid::parse_str(portfolio["id"].as_str().unwrap()).expect("a new UUID identity");
    assert_eq!(portfolio["name"], "Shared");
    assert_eq!(portfolio["quoteCurrency"], "EUR");
    assert_eq!(portfolio["allocationMode"], "simple");
    let assets = portfolio["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(
        assets[0]["asset"],
        json!({"provider": "yf", "symbol": "VWCE"})
    );
    assert_eq!(assets[0]["quantity"], "2.5");
    assert_eq!(assets[0]["targetWeight"], "90");
    assert!(assets[0].get("manualPrice").is_none());
    assert_eq!(assets[0]["aclassOverride"], "equity");
    assert_eq!(
        assets[0]["fees"]["feeStructure"],
        json!({"type": "fixed", "feeAmount": "2.95"})
    );
    let saved_at: Timestamp = portfolio["lastUpdatedAt"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(saved_at > Timestamp::now() - jiff::Span::new().minutes(1));
    assert_eq!(row_counts(&pool).await, (2, 2, 2));
}

/// GIVEN documents with a duplicate Provider and symbol, an out-of-range target and a
/// malformed quantity,
/// WHEN each is imported,
/// THEN each answers 400 naming the offending field and nothing is stored.
#[sqlx::test(migrations = "../../migrations")]
async fn rejects_invalid_documents_atomically(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let mut other_name = imported_asset("VWCE", "3", "100", "20");
    other_name["name"] = json!("Another name");
    let mut malformed = imported_asset("VWCE", "1", "100", "50");
    malformed["qty"] = json!("many");
    let cases = [
        (
            import_document(vec![imported_asset("VWCE", "1", "100", "50"), other_name]),
            "portfolios[0].assets[1].asset",
        ),
        (
            import_document(vec![imported_asset("VWCE", "1", "100", "150")]),
            "portfolios[0].assets[0].targetWeight",
        ),
        (
            import_document(vec![malformed]),
            "portfolios[0].assets[0].quantity",
        ),
    ];

    for (document, field) in cases {
        let import_id = store_raw_import(&pool, document, 60).await;

        let answer = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

        assert_eq!(answer.status, 400, "{}", answer.body);
        assert_eq!(answer.body["code"], "validation_error");
        assert_eq!(answer.body["errors"][0]["field"], field);
    }
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
}

/// GIVEN an invalid variable fee policy (maximum below minimum) on an asset,
/// WHEN the document is imported,
/// THEN it is rejected at the fee field and nothing is stored.
#[sqlx::test(migrations = "../../migrations")]
async fn rejects_invalid_fees(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let mut vwce = imported_asset("VWCE", "1", "100", "100");
    vwce["fees"] = json!({"feeStructure": {
        "type": "variable", "feeRate": "0.2", "minFee": "5", "maxFee": "1"
    }});
    let import_id = store_import(addr, import_document(vec![vwce])).await;

    let answer = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(
        answer.body["errors"][0]["field"],
        "portfolios[0].assets[0].fees.feeStructure.maxFee"
    );
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
}

/// GIVEN a document holding an asset that no provider knows,
/// WHEN it is imported,
/// THEN the whole import is rejected at that asset and nothing is stored;
/// but the same asset with a zero quantity is dropped and the rest is imported.
#[sqlx::test(migrations = "../../migrations")]
async fn rejects_held_unresolved_assets_but_drops_unheld_ones(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let held = store_import(
        addr,
        import_document(vec![
            imported_asset("VWCE", "1", "100", "50"),
            imported_asset("GHOST", "1", "10", "50"),
        ]),
    )
    .await;
    let unheld = store_import(
        addr,
        import_document(vec![
            imported_asset("VWCE", "1", "100", "100"),
            imported_asset("GHOST", "0", "10", "0"),
        ]),
    )
    .await;

    let rejected = post(addr, "/v2/portfolios/import", import_request(&held)).await;

    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_eq!(
        rejected.body["errors"][0]["field"],
        "portfolios[0].assets[1].asset"
    );
    assert_eq!(row_counts(&pool).await, (0, 0, 0));

    let accepted = post(addr, "/v2/portfolios/import", import_request(&unheld)).await;

    assert_eq!(accepted.status, 201, "{}", accepted.body);
    let assets = accepted.body["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0]["asset"]["symbol"], "VWCE");
    assert_eq!(row_counts(&pool).await, (1, 1, 1));
}

/// GIVEN assets the provider lists but cannot price,
/// WHEN they are imported with a positive price, with a zero price, and a priced asset
/// is imported with a zero price,
/// THEN the positive price stands in for the missing provider price, the zero price rejects
/// the import at that asset without storing anything, and a provider price needs no manual one.
#[sqlx::test(migrations = "../../migrations")]
async fn a_positive_manual_price_stands_in_for_a_missing_provider_price(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let unpriced_zero = store_import(
        addr,
        import_document(vec![imported_asset("NOPRICE", "1", "0", "100")]),
    )
    .await;
    let unpriced = store_import(
        addr,
        import_document(vec![imported_asset("NOPRICE", "1", "55", "100")]),
    )
    .await;
    let priced = store_import(
        addr,
        import_document(vec![imported_asset("VWCE", "1", "0", "100")]),
    )
    .await;

    let rejected = post(
        addr,
        "/v2/portfolios/import",
        import_request(&unpriced_zero),
    )
    .await;

    assert_eq!(rejected.status, 400, "{}", rejected.body);
    assert_eq!(
        rejected.body["errors"][0]["field"],
        "portfolios[0].assets[0].manualPrice"
    );
    assert_eq!(row_counts(&pool).await, (0, 0, 0));

    let manual = post(addr, "/v2/portfolios/import", import_request(&unpriced)).await;
    let provider = post(addr, "/v2/portfolios/import", import_request(&priced)).await;

    assert_eq!(
        (manual.status, provider.status),
        (201, 201),
        "{}",
        manual.body
    );
    assert_eq!(manual.body["assets"][0]["manualPrice"], "55");
    assert!(provider.body["assets"][0].get("manualPrice").is_none());
}

/// Returns the stored asset `symbol` of an imported Portfolio (the answer is ordered by symbol).
fn asset_of<'a>(portfolio: &'a Value, symbol: &str) -> &'a Value {
    portfolio["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|asset| asset["asset"]["symbol"] == symbol)
        .unwrap_or_else(|| panic!("{symbol} is not in {portfolio}"))
}

/// A Yahoo fake that is down: every request is answered with HTTP 503, and a test can assert
/// that none was made.
async fn down_yahoo() -> FakeProvider {
    FakeProvider::start(|_| Reply::status(503, "down")).await
}

/// GIVEN a document with a duplicate zero-quantity asset,
/// WHEN it is imported,
/// THEN the import answers 400 at the duplicate and nothing is stored.
#[sqlx::test(migrations = "../../migrations")]
async fn a_duplicate_zero_quantity_asset_rejects_the_import(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let import_id = store_import(
        addr,
        import_document(vec![
            imported_asset("VWCE", "1", "100", "100"),
            imported_asset("VWCE", "0", "100", "0"),
        ]),
    )
    .await;

    let answer = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(
        answer.body["errors"][0]["field"],
        "portfolios[0].assets[1].asset"
    );
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
}

/// GIVEN a document whose second asset has a malformed quantity and whose third has a
/// malformed target weight,
/// WHEN it is imported,
/// THEN each issue names the position of its own asset and nothing is stored.
#[sqlx::test(migrations = "../../migrations")]
async fn issues_after_a_malformed_asset_report_their_own_indexes(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let mut bad_quantity = imported_asset("AGGH", "1", "5", "10");
    bad_quantity["qty"] = json!("many");
    let mut bad_target = imported_asset("NOPRICE", "1", "5", "10");
    bad_target["targetWeight"] = json!("x");
    let import_id = store_raw_import(
        &pool,
        import_document(vec![
            imported_asset("VWCE", "1", "100", "80"),
            bad_quantity,
            bad_target,
        ]),
        60,
    )
    .await;

    let answer = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!(answer.status, 400, "{}", answer.body);
    let fields = answer.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|error| error["field"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        [
            "portfolios[0].assets[1].quantity",
            "portfolios[0].assets[2].targetWeight"
        ]
    );
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
}

/// GIVEN a priced asset carrying a stale imported price and an asset the provider lists
/// without a price, also carrying an imported price,
/// WHEN the document is imported,
/// THEN the stale price is dropped in favor of the live provider price and the other
/// imported price is kept.
#[sqlx::test(migrations = "../../migrations")]
async fn a_stale_imported_price_is_dropped_only_when_the_provider_has_a_price(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let import_id = store_import(
        addr,
        import_document(vec![
            imported_asset("VWCE", "1", "50", "50"),
            imported_asset("NOPRICE", "1", "55", "50"),
        ]),
    )
    .await;

    let answer = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!(answer.status, 201, "{}", answer.body);
    assert!(asset_of(&answer.body, "VWCE").get("manualPrice").is_none());
    assert_eq!(asset_of(&answer.body, "NOPRICE")["manualPrice"], "55");
}

/// GIVEN stored Yahoo listed assets (one priced, one priced in pence, with a stored GBP/EUR rate, one never priced, and
/// one whose last refresh failed without any price) and a Yahoo that is down and fails the test
/// on any request,
/// WHEN documents holding them are imported,
/// THEN every import is priced from storage alone: a stored price replaces the imported one,
/// a positive imported price stands in for a pending or failed market, and a held asset with
/// neither is rejected (400 when pending, 502 when the stored refresh failed with a provider
/// error) without storing anything; Yahoo is never contacted.
#[sqlx::test(migrations = "../../migrations")]
async fn imports_are_priced_from_stored_prices_without_contacting_yahoo(pool: PgPool) {
    use dcapal_backend::{
        app::domain::market_quote::PriceFailure,
        ports::outbound::repository::market_data::{MarketDataRepository, MarketPriceFailure},
    };
    common::store_listed_asset(&pool, "VWCE", "EUR", Some((120.5, 1_700_000_000))).await;
    common::store_listed_asset(&pool, "VOD.L", "GBp", Some((71.5, 1_700_000_000))).await;
    common::store_listed_asset(&pool, "PENDING", "EUR", None).await;
    common::store_listed_asset(&pool, "FLAKY", "EUR", None).await;
    store_fx_rate(&pool, "GBP", "EUR", 1.2).await;
    let failed = dcapal_backend::app::domain::entity::MarketKey::yahoo("flaky/eur");
    let failure = PriceFailure::provider_error("Yahoo answered HTTP 503");
    MarketDataRepository::new(pool.clone())
        .record_price_failures(&[MarketPriceFailure {
            key: &failed,
            failure: &failure,
        }])
        .await
        .unwrap();
    let fake = down_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let stored = store_import(
        addr,
        import_document(vec![
            imported_asset("VWCE", "1", "50", "40"),
            imported_asset("VOD.L", "1", "9999", "30"),
            imported_asset("PENDING", "1", "55", "20"),
            imported_asset("FLAKY", "1", "42", "10"),
        ]),
    )
    .await;
    let pending_without_price = store_import(
        addr,
        import_document(vec![imported_asset("PENDING", "1", "0", "100")]),
    )
    .await;
    let failed_without_price = store_import(
        addr,
        import_document(vec![imported_asset("FLAKY", "1", "0", "100")]),
    )
    .await;

    let imported = post(addr, "/v2/portfolios/import", import_request(&stored)).await;

    assert_eq!(imported.status, 201, "{}", imported.body);
    assert!(
        asset_of(&imported.body, "VWCE")
            .get("manualPrice")
            .is_none()
    );
    assert!(
        asset_of(&imported.body, "VOD.L")
            .get("manualPrice")
            .is_none()
    );
    assert_eq!(asset_of(&imported.body, "PENDING")["manualPrice"], "55");
    assert_eq!(asset_of(&imported.body, "FLAKY")["manualPrice"], "42");
    assert_eq!(row_counts(&pool).await, (1, 4, 4));

    let pending = post(
        addr,
        "/v2/portfolios/import",
        import_request(&pending_without_price),
    )
    .await;
    assert_eq!(pending.status, 400, "{}", pending.body);
    assert_eq!(
        pending.body["errors"][0]["field"],
        "portfolios[0].assets[0].manualPrice"
    );

    let failed = post(
        addr,
        "/v2/portfolios/import",
        import_request(&failed_without_price),
    )
    .await;
    assert_eq!(failed.status, 502, "{}", failed.body);
    assert_eq!(row_counts(&pool).await, (1, 4, 4));
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

/// GIVEN stored listed assets priced in USD (no USD/EUR rate stored) and in CHF (CHF/EUR rate
/// stored), and EUR imports of both carrying imported prices, and one of the USD asset alone
/// without an imported price,
/// WHEN they are imported,
/// THEN the imported price is kept for the USD asset, whose stored price cannot be converted
/// (v1 would otherwise show 0), and dropped for the CHF one in favor of the provider price,
/// and an asset without an imported price is still accepted.
#[sqlx::test(migrations = "../../migrations")]
async fn an_imported_price_is_kept_while_the_provider_price_cannot_be_converted(pool: PgPool) {
    let fake = down_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    common::store_listed_asset(&pool, "AAPL", "USD", Some((190.0, 1_700_000_000))).await;
    common::store_listed_asset(&pool, "NESN", "CHF", Some((95.0, 1_700_000_000))).await;
    store_fx_rate(&pool, "CHF", "EUR", 1.05).await;
    let both = store_import(
        addr,
        import_document(vec![
            imported_asset("AAPL", "1", "77", "50"),
            imported_asset("NESN", "1", "88", "50"),
        ]),
    )
    .await;
    let unpriced = store_import(
        addr,
        import_document(vec![imported_asset("AAPL", "1", "0", "100")]),
    )
    .await;

    let imported = post(addr, "/v2/portfolios/import", import_request(&both)).await;
    let accepted = post(addr, "/v2/portfolios/import", import_request(&unpriced)).await;

    assert_eq!(imported.status, 201, "{}", imported.body);
    assert_eq!(asset_of(&imported.body, "AAPL")["manualPrice"], "77");
    assert!(
        asset_of(&imported.body, "NESN")
            .get("manualPrice")
            .is_none()
    );
    assert_eq!(accepted.status, 201, "{}", accepted.body);
}

/// GIVEN a Yahoo that is down and an import of an asset no stored data knows,
/// WHEN it is imported,
/// THEN the asset cannot be resolved, the import is rejected at that asset and nothing is
/// stored; the same import succeeds once the asset is stored (no price request at any point).
#[sqlx::test(migrations = "../../migrations")]
async fn an_asset_stored_earlier_imports_while_yahoo_is_down(pool: PgPool) {
    let fake = down_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let import_id = store_import(
        addr,
        import_document(vec![imported_asset("VWCE", "1", "0", "100")]),
    )
    .await;

    let rejected = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;
    assert!(rejected.status >= 400, "{}", rejected.body);
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
    let requests_before = fake.requests().len();

    common::store_listed_asset(&pool, "VWCE", "EUR", Some((120.5, 1_700_000_000))).await;
    let accepted = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!(accepted.status, 201, "{}", accepted.body);
    assert!(accepted.body["assets"][0].get("manualPrice").is_none());
    assert_eq!(fake.requests().len(), requests_before);
}

/// GIVEN a document of 51 assets,
/// WHEN it is imported,
/// THEN the import answers 400 at the first asset beyond the 50 allowed, no provider is
/// asked and nothing is stored.
#[sqlx::test(migrations = "../../migrations")]
async fn more_than_fifty_assets_reject_the_import(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let assets = (0..51)
        .map(|index| imported_asset(&format!("S{index}"), "0", "0", "0"))
        .collect();
    let import_id = store_raw_import(&pool, import_document(assets), 60).await;

    let answer = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;

    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(
        answer.body["errors"][0]["field"],
        "portfolios[0].assets[50]"
    );
    assert!(fake.requests().is_empty());
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
}

/// GIVEN zero-quantity assets with imported prices, one the provider prices and one it
/// lists without a price, and another document whose zero-quantity asset has no price at all,
/// WHEN they are imported,
/// THEN the provider-priced one loses its imported price, the other keeps it, and the
/// unpriced one is still allowed because it is not held.
#[sqlx::test(migrations = "../../migrations")]
async fn zero_quantity_assets_get_the_same_price_treatment(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let priced = store_import(
        addr,
        import_document(vec![
            imported_asset("AGGH", "1", "0", "40"),
            imported_asset("VWCE", "0", "50", "30"),
            imported_asset("NOPRICE", "0", "55", "30"),
        ]),
    )
    .await;
    let unpriced = store_import(
        addr,
        import_document(vec![
            imported_asset("AGGH", "1", "0", "50"),
            imported_asset("NOPRICE", "0", "0", "50"),
        ]),
    )
    .await;

    let first = post(addr, "/v2/portfolios/import", import_request(&priced)).await;
    let second = post(addr, "/v2/portfolios/import", import_request(&unpriced)).await;

    assert_eq!((first.status, second.status), (201, 201), "{}", first.body);
    assert!(asset_of(&first.body, "VWCE").get("manualPrice").is_none());
    assert_eq!(asset_of(&first.body, "NOPRICE")["manualPrice"], "55");
    assert!(
        asset_of(&second.body, "NOPRICE")
            .get("manualPrice")
            .is_none()
    );
}

/// GIVEN an unknown, an expired and a malformed import identifier,
/// WHEN each is imported,
/// THEN each answers 404 and no Portfolio data is created.
#[sqlx::test(migrations = "../../migrations")]
async fn missing_or_expired_imports_create_nothing(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let expired = store_raw_import(
        &pool,
        import_document(vec![imported_asset("VWCE", "1", "100", "100")]),
        -60,
    )
    .await;

    for id in [
        Uuid::new_v4().simple().to_string(),
        expired,
        "nope".to_string(),
    ] {
        let answer = post(addr, "/v2/portfolios/import", import_request(&id)).await;

        assert_eq!(answer.status, 404, "{}", answer.body);
        assert_eq!(answer.body["code"], "not_found");
    }
    assert_eq!(row_counts(&pool).await, (0, 0, 0));
}

/// A Strategic Portfolio with settings, fees, basis costs and manual prices.
fn source_portfolio(id: Uuid) -> Value {
    json!({
        "id": id,
        "name": "Core",
        "quoteCurrency": "EUR",
        "allocationMode": "strategic",
        "driftBand": "2.5",
        "fees": {"maxFeeImpact": "1.5", "feeStructure": {
            "type": "variable", "feeRate": "0.19", "minFee": "1", "maxFee": "5"}},
        "assets": [
            {"asset": {"provider": "yf", "symbol": "VWCE"}, "aclassOverride": null,
             "quantity": "10.5", "targetWeight": null, "manualPrice": "101.25",
             "averageBuyPrice": "90.1",
             "fees": {"feeStructure": {"type": "fixed", "feeAmount": "2.95"}}},
            {"asset": {"provider": "yf", "symbol": "AGGH"}, "aclassOverride": "bond",
             "quantity": "4", "targetWeight": null, "manualPrice": null,
             "averageBuyPrice": "5", "fees": null}
        ],
        "strategicAllocation": {
            "assetClassTargets": [
                {"assetClass": "equity", "targetWeight": "60"},
                {"assetClass": "bond", "targetWeight": "40"}],
            "assetTargets": [
                {"asset": {"provider": "yf", "symbol": "VWCE"}, "relativeTargetWeight": "100"},
                {"asset": {"provider": "yf", "symbol": "AGGH"}, "relativeTargetWeight": "100"}]
        },
        "lastUpdatedAt": "2026-01-01T00:00:00Z"
    })
}

/// Saves `portfolio` through synchronization and returns its canonical stored form.
async fn save_source(addr: SocketAddr, portfolio: Value) -> Value {
    let answer = post(
        addr,
        "/v2/sync/portfolios",
        json!({"schemaVersion": 2, "portfolios": [portfolio], "deletedPortfolios": []}),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.body["updatedPortfolios"][0].clone()
}

/// Reads the version columns of a stored Portfolio row as text.
async fn source_timestamps(pool: &PgPool, id: Uuid) -> (String, String) {
    sqlx::query_as("SELECT last_updated_at::text, updated_at::text FROM portfolios WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Reads every stored Portfolio of the user through synchronization.
async fn stored_portfolios(addr: SocketAddr) -> Vec<Value> {
    let answer = post(
        addr,
        "/v2/sync/portfolios",
        json!({"schemaVersion": 2, "portfolios": [], "deletedPortfolios": []}),
    )
    .await;
    answer.body["updatedPortfolios"].as_array().unwrap().clone()
}

/// GIVEN a Strategic Portfolio with fees, basis costs, manual prices and Strategic targets,
/// WHEN it is cloned,
/// THEN the copy has a new identity and a fresh timestamp, carries every saved value of the
/// source, and the source is exactly as it was.
#[sqlx::test(migrations = "../../migrations")]
async fn clones_a_portfolio_into_an_independent_copy(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let source_id = Uuid::now_v7();
    let source = save_source(addr, source_portfolio(source_id)).await;
    let source_row_before = source_timestamps(&pool, source_id).await;

    let answer = post(
        addr,
        &format!("/v2/portfolios/{source_id}/clone"),
        json!({}),
    )
    .await;

    assert_eq!(answer.status, 201, "{}", answer.body);
    let copy = answer.body;
    assert_ne!(copy["id"].as_str().unwrap(), source_id.to_string());
    let comparable = |portfolio: &Value| {
        let mut portfolio = portfolio.clone();
        let object = portfolio.as_object_mut().unwrap();
        object.remove("id");
        object.remove("lastUpdatedAt");
        portfolio
    };
    assert_eq!(comparable(&copy), comparable(&source));
    let copied_at: Timestamp = copy["lastUpdatedAt"].as_str().unwrap().parse().unwrap();
    assert!(copied_at > Timestamp::now() - jiff::Span::new().minutes(1));

    let stored = stored_portfolios(addr).await;
    assert_eq!(stored.len(), 2);
    let original = stored
        .iter()
        .find(|portfolio| portfolio["id"] == source["id"])
        .unwrap();
    assert_eq!(original, &source, "the source must be unchanged");
    assert_eq!(source_timestamps(&pool, source_id).await, source_row_before);
    assert_eq!(row_counts(&pool).await, (2, 4, 4));
}

/// GIVEN an unknown Portfolio, a deleted Portfolio and a Portfolio of another user,
/// WHEN each is cloned,
/// THEN the unknown and deleted ones answer 404, the foreign one answers 403, and no
/// Portfolio is created.
#[sqlx::test(migrations = "../../migrations", fixtures("users", "portfolio"))]
async fn cloning_requires_a_live_portfolio_of_the_caller(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let deleted_id = Uuid::now_v7();
    save_source(addr, source_portfolio(deleted_id)).await;
    let tombstone = post(
        addr,
        "/v2/sync/portfolios",
        json!({"schemaVersion": 2, "portfolios": [], "deletedPortfolios": [deleted_id]}),
    )
    .await;
    assert_eq!(tombstone.status, 200, "{}", tombstone.body);
    let portfolios_before = row_counts(&pool).await;
    let foreign = "10000000-0000-0000-0000-000000000001";

    for (id, status) in [
        (Uuid::now_v7().to_string(), 404),
        (deleted_id.to_string(), 404),
        (foreign.to_string(), 403),
    ] {
        let answer = post(addr, &format!("/v2/portfolios/{id}/clone"), json!({})).await;

        assert_eq!(answer.status, status, "{id}: {}", answer.body);
    }
    assert_eq!(row_counts(&pool).await, portfolios_before);
}

/// GIVEN a stored Portfolio whose data no longer satisfies the v2 rules (a target with
/// three decimal places, as legacy writers could store),
/// WHEN it is cloned,
/// THEN the clone is rejected with 400 and leaves no Portfolio data behind.
#[sqlx::test(migrations = "../../migrations")]
async fn a_failed_clone_leaves_no_partial_portfolio(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let source_id = Uuid::now_v7();
    let simple = json!({
        "id": source_id, "name": "Legacy", "quoteCurrency": "EUR",
        "allocationMode": "simple", "fees": null,
        "assets": [{"asset": {"provider": "yf", "symbol": "VWCE"}, "quantity": "1",
                    "targetWeight": "100", "manualPrice": "10", "fees": null}],
        "strategicAllocation": null, "lastUpdatedAt": "2026-01-01T00:00:00Z"
    });
    save_source(addr, simple).await;
    sqlx::query("UPDATE portfolio_asset_allocation SET weight = 33.333")
        .execute(&pool)
        .await
        .unwrap();
    let before = row_counts(&pool).await;

    let answer = post(
        addr,
        &format!("/v2/portfolios/{source_id}/clone"),
        json!({}),
    )
    .await;

    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(row_counts(&pool).await, before);
}

/// A fiat asset of the catalog, as stored market data holds it.
fn fiat(id: &str) -> dcapal_backend::app::domain::entity::Asset {
    use dcapal_backend::app::domain::entity::{Asset, Fiat};
    Asset::Fiat(Fiat::new(id.into(), id.to_uppercase()))
}

/// Stores a priced `base`/`quote` FX market, as the price worker keeps them.
async fn store_fx_rate(pool: &PgPool, base: &str, quote: &str, rate: f64) {
    use dcapal_backend::{
        app::domain::entity::{Market, Price, market_id},
        ports::outbound::repository::market_data::MarketDataRepository,
    };
    let repo = MarketDataRepository::new(pool.clone());
    let (base, quote) = (fiat(&base.to_lowercase()), fiat(&quote.to_lowercase()));
    for asset in [&base, &quote] {
        repo.store_asset(asset).await.unwrap();
    }
    let market = Market::new(
        market_id(base.id(), quote.id()),
        base.clone(),
        quote.clone(),
        Some(Price::new(rate, Timestamp::now())),
    );
    repo.store_market(&market).await.unwrap();
}

/// An imported fiat cash asset.
fn imported_cash(symbol: &str, qty: &str, price: &str, target: &str) -> Value {
    json!({
        "symbol": symbol, "name": symbol, "aclass": "CASH", "baseCcy": symbol,
        "price": price, "qty": qty, "targetWeight": target, "provider": "YF"
    })
}

/// Reads the stored Portfolios of the caller through the v1 synchronization.
async fn v1_portfolios(addr: SocketAddr) -> Answer {
    post(
        addr,
        "/v1/sync/portfolios",
        json!({"portfolios": [], "deletedPortfolios": []}),
    )
    .await
}

/// The v1 asset of `symbol` in `portfolio`.
fn v1_asset<'a>(portfolio: &'a Value, symbol: &str) -> &'a Value {
    portfolio["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|asset| asset["symbol"] == symbol)
        .unwrap_or_else(|| panic!("{symbol} is not in {portfolio}"))
}

/// Reads a v1 decimal, sent as a string or a number.
fn v1_decimal(value: &Value) -> f64 {
    value
        .as_str()
        .map_or_else(|| value.as_f64().unwrap(), |text| text.parse().unwrap())
}

/// GIVEN an imported USD Portfolio of a listed EUR asset, an EUR cash asset whose exported
/// price was 0.9, an unheld asset Yahoo cannot price and a cash asset without an FX rate,
/// and a stored EUR/USD rate of 1.25,
/// WHEN the Portfolio is read through the v1 synchronization, and then cloned and read again,
/// THEN both answer 200; the listed asset is priced at its stored EUR price converted to USD,
/// the EUR cash at the FX rate, and the ones with no price or no rate at 0, for the imported
/// Portfolio and its clone alike, and an average buy price of 0 (no cost basis).
#[sqlx::test(migrations = "../../migrations")]
async fn v1_sync_prices_imported_and_cloned_assets_from_stored_prices(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    store_fx_rate(&pool, "EUR", "USD", 1.25).await;
    let import_id = store_import(
        addr,
        json!({"name": "Shared", "quoteCcy": "usd", "assets": [
            imported_asset("VWCE", "2", "50", "50"),
            imported_cash("EUR", "100", "0.9", "50"),
            imported_cash("CHF", "0", "0.8", "0"),
            imported_asset("NOPRICE", "0", "0", "0"),
        ]}),
    )
    .await;
    let imported = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;
    assert_eq!(imported.status, 201, "{}", imported.body);
    assert!(asset_of(&imported.body, "EUR").get("manualPrice").is_none());
    let imported_id = imported.body["id"].as_str().unwrap().to_string();

    let first = v1_portfolios(addr).await;

    assert_eq!(first.status, 200, "{}", first.body);
    let portfolios = first.body["updatedPortfolios"].as_array().unwrap();
    assert_eq!(portfolios.len(), 1);
    let expected = [
        ("VWCE", 150.625),
        ("EUR", 1.25),
        ("CHF", 0.0),
        ("NOPRICE", 0.0),
    ];
    for (symbol, price) in expected {
        let asset = v1_asset(&portfolios[0], symbol);
        assert_eq!(v1_decimal(&asset["price"]), price, "{symbol}");
        // The market price is not shown as a cost basis; 0 displays as the current price.
        assert_eq!(v1_decimal(&asset["averageBuyPrice"]), 0.0, "{symbol}");
    }

    let cloned = post(
        addr,
        &format!("/v2/portfolios/{imported_id}/clone"),
        json!({}),
    )
    .await;
    assert_eq!(cloned.status, 201, "{}", cloned.body);
    let second = v1_portfolios(addr).await;
    assert_eq!(second.status, 200, "{}", second.body);
    let portfolios = second.body["updatedPortfolios"].as_array().unwrap();
    assert_eq!(portfolios.len(), 2);
    for portfolio in portfolios {
        for (symbol, price) in expected {
            let asset = v1_asset(portfolio, symbol);
            assert_eq!(v1_decimal(&asset["price"]), price, "{symbol}");
        }
    }
}

/// GIVEN an imported Portfolio with a provider-priced asset and an asset that keeps its imported
/// manual price because Yahoo cannot price it, and a v1 client that reads it,
/// WHEN the client saves it unchanged and reads it again, twice in a row,
/// THEN every read answers 200 with an average buy price of 0 and the same-currency stored
/// price (no conversion) for the priced asset, the kept manual price stays 55, and the average
/// buy price column stays NULL after each save: no price is ever turned into a cost basis.
#[sqlx::test(migrations = "../../migrations")]
async fn a_v1_round_trip_never_invents_a_cost_basis(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let import_id = store_import(
        addr,
        json!({"name": "Shared", "quoteCcy": "eur", "assets": [
            imported_asset("AGGH", "1", "0", "50"),
            imported_asset("NOPRICE", "1", "55", "50"),
        ]}),
    )
    .await;
    let imported = post(addr, "/v2/portfolios/import", import_request(&import_id)).await;
    assert_eq!(imported.status, 201, "{}", imported.body);

    for cycle in 1..=2 {
        let read = v1_portfolios(addr).await;
        assert_eq!(read.status, 200, "{}", read.body);
        let mut portfolio = read.body["updatedPortfolios"][0].clone();
        assert_eq!(v1_decimal(&v1_asset(&portfolio, "AGGH")["price"]), 5.1);
        assert_eq!(v1_decimal(&v1_asset(&portfolio, "NOPRICE")["price"]), 55.0);
        for symbol in ["AGGH", "NOPRICE"] {
            let basis = v1_decimal(&v1_asset(&portfolio, symbol)["averageBuyPrice"]);
            assert_eq!(basis, 0.0, "{symbol} in cycle {cycle}");
        }
        portfolio["lastUpdatedAt"] =
            json!((Timestamp::now() + jiff::Span::new().hours(cycle)).to_string());

        let saved = post(
            addr,
            "/v1/sync/portfolios",
            json!({"portfolios": [portfolio], "deletedPortfolios": []}),
        )
        .await;

        assert_eq!(saved.status, 200, "{}", saved.body);
        let bases: Vec<(Option<String>,)> =
            sqlx::query_as("SELECT average_buy_price::text FROM portfolio_asset")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(bases.len(), 2);
        assert!(bases.iter().all(|(basis,)| basis.is_none()), "{bases:?}");
    }
}

/// GIVEN an import of fiat cash whose exported price is 0, and one of cash labelled as another
/// class with an exported price,
/// WHEN each is imported,
/// THEN both are accepted, and no cash asset keeps a manual price: cash is valued at the
/// current FX rate, never at the rate of the export.
#[sqlx::test(migrations = "../../migrations")]
async fn imported_fiat_cash_never_keeps_a_manual_price(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    let zero = store_import(
        addr,
        json!({"name": "Cash", "quoteCcy": "eur", "assets": [
            imported_cash("EUR", "100", "0", "100")]}),
    )
    .await;
    let relabelled = store_import(
        addr,
        json!({"name": "Cash", "quoteCcy": "eur", "assets": [
            json!({"symbol": "USD", "name": "USD", "aclass": "EQUITY", "baseCcy": "USD",
                   "price": "0.9", "qty": "100", "targetWeight": "100", "provider": "YF"})]}),
    )
    .await;

    let first = post(addr, "/v2/portfolios/import", import_request(&zero)).await;
    let second = post(addr, "/v2/portfolios/import", import_request(&relabelled)).await;

    assert_eq!((first.status, second.status), (201, 201), "{}", second.body);
    assert!(asset_of(&first.body, "EUR").get("manualPrice").is_none());
    assert!(asset_of(&second.body, "USD").get("manualPrice").is_none());
}

/// GIVEN a Portfolio saved by a v1 client with a price of 0 and an average buy price of 50 for
/// a listed asset whose stored price is 120.5 EUR, in an EUR Portfolio,
/// WHEN it is read through the v1 synchronization,
/// THEN the price is the stored provider price and the average buy price is still 50, so the
/// cost basis is never sent back as a manual price.
#[sqlx::test(migrations = "../../migrations")]
async fn a_cost_basis_alone_is_not_returned_as_the_price(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    common::store_listed_asset(&pool, "VWCE", "EUR", Some((120.5, 1_700_000_000))).await;
    let portfolio = json!({
        "id": Uuid::now_v7(), "name": "Mine", "quoteCcy": "EUR", "fees": null,
        "assets": [{
            "symbol": "VWCE", "name": "VWCE", "aclass": "EQUITY", "baseCcy": "EUR",
            "provider": "YF", "qty": "2", "targetWeight": "100",
            "price": "0", "averageBuyPrice": "50", "fees": null}],
        "lastUpdatedAt": "2026-01-01T00:00:00Z"
    });
    let saved = post(
        addr,
        "/v1/sync/portfolios",
        json!({"portfolios": [portfolio], "deletedPortfolios": []}),
    )
    .await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    let manual: Option<String> =
        sqlx::query_scalar("SELECT manual_price::text FROM portfolio_asset")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(manual, None, "a price of 0 is stored as no price");

    let read = v1_portfolios(addr).await;

    assert_eq!(read.status, 200, "{}", read.body);
    let asset = v1_asset(&read.body["updatedPortfolios"][0], "VWCE");
    assert_eq!(v1_decimal(&asset["price"]), 120.5);
    assert_eq!(v1_decimal(&asset["averageBuyPrice"]), 50.0);
}

/// GIVEN a Portfolio holding a listed asset whose stored manual price is 0 (as left by rolling
/// back to an older backend that stores 0 for assets it cannot price) and whose stored price
/// is 120.5 EUR, in an EUR Portfolio,
/// WHEN it is read through the v1 synchronization,
/// THEN the asset is priced at the stored provider price: a manual price of 0 counts as no price.
#[sqlx::test(migrations = "../../migrations")]
async fn a_zero_manual_price_is_filled_like_a_missing_one(pool: PgPool) {
    let fake = fake_yahoo().await;
    let addr = serve_with_yahoo(&pool, &fake).await;
    common::store_listed_asset(&pool, "VWCE", "EUR", Some((120.5, 1_700_000_000))).await;
    let portfolio = json!({
        "id": Uuid::now_v7(), "name": "Mine", "quoteCcy": "EUR", "fees": null,
        "assets": [{
            "symbol": "VWCE", "name": "VWCE", "aclass": "EQUITY", "baseCcy": "EUR",
            "provider": "YF", "qty": "2", "targetWeight": "100",
            "price": "0", "averageBuyPrice": "0", "fees": null}],
        "lastUpdatedAt": "2026-01-01T00:00:00Z"
    });
    let saved = post(
        addr,
        "/v1/sync/portfolios",
        json!({"portfolios": [portfolio], "deletedPortfolios": []}),
    )
    .await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    sqlx::query("UPDATE portfolio_asset SET manual_price = 0, average_buy_price = 0")
        .execute(&pool)
        .await
        .unwrap();

    let read = v1_portfolios(addr).await;

    assert_eq!(read.status, 200, "{}", read.body);
    let asset = v1_asset(&read.body["updatedPortfolios"][0], "VWCE");
    assert_eq!(v1_decimal(&asset["price"]), 120.5);
}
