//! REST contract tests of the v1 market-data endpoints (`/assets/crypto`,
//! `/assets/fiat` and `/price/{asset}`), run against a real server and the test
//! database. The v1 routes are public: every request is sent without any
//! authorization header.

use std::net::SocketAddr;

use serde_json::{Value, json};
use sqlx::PgPool;

mod common;

use common::{ProviderUrls, serve};
use dcapal_backend::{
    app::domain::entity::{Asset, Crypto, Fiat, Market, Price, market_id},
    ports::outbound::repository::market_data::MarketDataRepository,
};

/// Calls a v1 route without credentials and returns its status and JSON body
/// (`null` when the body is not JSON).
async fn get(addr: SocketAddr, path: &str) -> (u16, Value) {
    let response = reqwest::get(format!("http://{addr}{path}")).await.unwrap();
    let status = response.status().as_u16();
    (status, response.json().await.unwrap_or(Value::Null))
}

/// Sorts a JSON array of assets by `id`, so lists are compared without
/// depending on order.
fn sorted_by_id(value: Value) -> Value {
    let mut items = value.as_array().cloned().unwrap_or_default();
    items.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    Value::Array(items)
}

/// A crypto asset whose display symbol differs from its upper-case id, as in
/// production data.
fn crypto(id: &str, symbol: &str) -> Asset {
    Asset::Crypto(Crypto {
        id: id.into(),
        symbol: symbol.into(),
    })
}

fn fiat(id: &str, symbol: &str) -> Asset {
    Asset::Fiat(Fiat::new(id.into(), symbol.into()))
}

/// Stores the given assets in the catalog.
async fn store_assets(repo: &MarketDataRepository, assets: &[&Asset]) {
    for asset in assets {
        repo.store_asset(asset).await.unwrap();
    }
}

/// Stores the `base`/`quote` market, priced at `price` observed at `ts` when
/// given.
async fn store_market(
    repo: &MarketDataRepository,
    base: &Asset,
    quote: &Asset,
    price: Option<(f64, jiff::Timestamp)>,
) {
    let market = Market::new(
        market_id(base.id(), quote.id()),
        base.clone(),
        quote.clone(),
        price.map(|(px, ts)| Price::new(px, ts)),
    );
    repo.store_market(&market).await.unwrap();
}

/// GIVEN a catalog of two crypto assets and two fiat currencies,
/// WHEN `/assets/crypto` and `/assets/fiat` are called without credentials,
/// THEN each answers 200 with exactly the objects `{"type", "id", "symbol"}` of
/// its asset class, compared regardless of order.
#[sqlx::test(migrations = "../../migrations")]
async fn asset_lists_answer_with_type_id_and_symbol(pool: PgPool) {
    let repo = MarketDataRepository::new(pool.clone());
    let (btc, eth) = (crypto("btc", "Bitcoin"), crypto("eth", "Ethereum"));
    let (eur, usd) = (fiat("eur", "Euro"), fiat("usd", "US Dollar"));
    store_assets(&repo, &[&eth, &btc, &usd, &eur]).await;
    let addr = serve(&pool, ProviderUrls::default()).await;

    let (crypto_status, crypto_list) = get(addr, "/assets/crypto").await;
    let (fiat_status, fiat_list) = get(addr, "/assets/fiat").await;

    assert_eq!(crypto_status, 200);
    assert_eq!(
        sorted_by_id(crypto_list),
        json!([
            {"type": "Crypto", "id": "btc", "symbol": "Bitcoin"},
            {"type": "Crypto", "id": "eth", "symbol": "Ethereum"},
        ])
    );
    assert_eq!(fiat_status, 200);
    assert_eq!(
        sorted_by_id(fiat_list),
        json!([
            {"type": "Fiat", "id": "eur", "symbol": "Euro"},
            {"type": "Fiat", "id": "usd", "symbol": "US Dollar"},
        ])
    );
}

/// GIVEN stored BTC/EUR, BTC/USD and USD/EUR prices observed at a known time,
/// WHEN `/price` is called for a direct pair, an inverse pair and a same-asset
/// pair without credentials,
/// THEN each answers 200 with a numeric `price` and a Unix-seconds `ts`: the
/// stored price, its inverse and the observation time for the first two, and 1
/// with an integer `ts` (the current time) for the same-asset pair.
#[sqlx::test(migrations = "../../migrations")]
async fn price_converts_direct_inverse_and_same_asset_pairs(pool: PgPool) {
    let repo = MarketDataRepository::new(pool.clone());
    let (btc, eur, usd) = (
        crypto("btc", "Bitcoin"),
        fiat("eur", "Euro"),
        fiat("usd", "US Dollar"),
    );
    store_assets(&repo, &[&btc, &eur, &usd]).await;
    let ts = jiff::Timestamp::from_second(1_700_000_000).unwrap();
    store_market(&repo, &btc, &eur, Some((40_000.5, ts))).await;
    store_market(&repo, &btc, &usd, Some((44_000.25, ts))).await;
    store_market(&repo, &usd, &eur, Some((0.9, ts))).await;
    let addr = serve(&pool, ProviderUrls::default()).await;

    let (direct_status, direct) = get(addr, "/price/btc?quote=eur").await;
    let (inverse_status, inverse) = get(addr, "/price/eur?quote=usd").await;
    let (same_status, same) = get(addr, "/price/btc?quote=btc").await;

    assert_eq!(direct_status, 200);
    assert_eq!(direct, json!({"price": 40_000.5, "ts": 1_700_000_000}));
    assert_eq!(inverse_status, 200);
    assert_eq!(inverse, json!({"price": 1. / 0.9, "ts": 1_700_000_000}));
    assert_eq!(same_status, 200);
    assert_eq!(same["price"], json!(1.0));
    assert!(same["ts"].is_i64() || same["ts"].is_u64(), "{same}");
}

/// GIVEN a known asset with a market that has no price yet and an asset nobody
/// stored, WHEN `/price` is requested for each without credentials,
/// THEN the unknown asset is answered 400 and the known asset without a price
/// is answered 404.
#[sqlx::test(migrations = "../../migrations")]
async fn price_errors_distinguish_unknown_assets_from_missing_prices(pool: PgPool) {
    let repo = MarketDataRepository::new(pool.clone());
    let (eth, eur) = (crypto("eth", "Ethereum"), fiat("eur", "Euro"));
    store_assets(&repo, &[&eth, &eur]).await;
    store_market(&repo, &eth, &eur, None).await;
    let addr = serve(&pool, ProviderUrls::default()).await;

    let (unknown, _) = get(addr, "/price/doge?quote=eur").await;
    let (no_price, _) = get(addr, "/price/eth?quote=eur").await;

    assert_eq!(unknown, 400);
    assert_eq!(no_price, 404);
}
