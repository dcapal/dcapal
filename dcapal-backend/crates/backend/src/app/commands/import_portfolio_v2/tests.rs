//! Unit tests of the pure mapping from an imported v1 document to a v2 aggregate.
//! The end-to-end import flow is covered by `tests/portfolio_import_clone_v2.rs`.

use jiff::Timestamp;
use rust_decimal::dec;
use serde_json::{Value, json};
use uuid::Uuid;

use super::draft::{asset_path, from_payload};
use crate::app::domain::{
    asset::AssetRef,
    portfolio::{AllocationMode, AssetClass, FeeStructure, Provider},
};

fn asset(symbol: &str) -> Value {
    json!({
        "symbol": symbol, "name": "Name", "aclass": "EQUITY", "baseCcy": "EUR",
        "price": "100.5", "qty": "2", "targetWeight": "50", "provider": "YF"
    })
}

fn import_document(assets: Vec<Value>) -> Value {
    json!({"name": "Mine", "quoteCcy": "eur", "assets": assets})
}

fn issue_paths(payload: &Value) -> Vec<String> {
    from_payload(payload, Uuid::nil(), Timestamp::now())
        .expect_err("document should be rejected")
        .issues
        .iter()
        .map(|issue| issue.path.render())
        .collect()
}

#[test]
fn maps_a_document_to_a_simple_aggregate_with_the_given_identity() {
    // GIVEN a valid normalized document with a fixed-fee policy and one asset,
    // WHEN it is mapped for a new Portfolio id and instant,
    // THEN the aggregate is in Simple mode with the new identity and instant, the
    // currency is upper-case, the price becomes the manual price, the class becomes an
    // override and the fees are kept.
    let id = Uuid::from_u128(5);
    let now = Timestamp::from_second(1_700_000_000).unwrap();
    let mut payload = import_document(vec![asset("vwce")]);
    payload["fees"] =
        json!({"maxFeeImpact": "1.5", "feeStructure": {"type": "fixed", "feeAmount": "2.95"}});

    let draft = from_payload(&payload, id, now).unwrap().aggregate;

    assert_eq!(draft.id, id);
    assert_eq!(draft.last_updated_at, now);
    assert_eq!(draft.name, "Mine");
    assert_eq!(draft.quote_currency, "EUR");
    assert_eq!(draft.allocation_mode, AllocationMode::Simple);
    let fees = draft.fees.unwrap();
    assert_eq!(fees.max_fee_impact, Some(dec!(1.5)));
    assert_eq!(
        fees.fee_structure,
        FeeStructure::Fixed {
            fee_amount: dec!(2.95)
        }
    );
    let asset = &draft.assets[0];
    assert_eq!(asset.asset, AssetRef::new(Provider::YF, "VWCE"));
    assert_eq!(asset.quantity, dec!(2));
    assert_eq!(asset.target_weight, Some(dec!(50)));
    assert_eq!(asset.manual_price, Some(dec!(100.5)));
    assert_eq!(asset.asset_class_override, Some(AssetClass::Equity));
    assert_eq!(asset.average_buy_price, None);
}

#[test]
fn filters_unsupported_providers_and_maps_kraken_fiat_cash_to_yahoo() {
    // GIVEN a document with an unsupported provider, a crypto asset on the DCAPal
    // alias and a fiat currency listed as Kraken cash,
    // WHEN it is mapped,
    // THEN the unsupported asset is gone and the others keep their order, with fiat
    // cash on Yahoo and crypto on Kraken.
    let mut unsupported = asset("SPY");
    unsupported["provider"] = json!("IBKR");
    let mut crypto = asset("btc");
    crypto["provider"] = json!("DCAPal");
    crypto["aclass"] = json!("CRYPTO");
    let mut cash = asset("EUR");
    cash["provider"] = json!("Kraken");
    cash["aclass"] = json!("CURRENCY");

    let draft = from_payload(
        &import_document(vec![unsupported, crypto, cash]),
        Uuid::nil(),
        Timestamp::now(),
    )
    .unwrap()
    .aggregate;

    let references: Vec<_> = draft
        .assets
        .iter()
        .map(|asset| asset.asset.clone())
        .collect();
    assert_eq!(
        references,
        [
            AssetRef::new(Provider::Kraken, "BTC"),
            AssetRef::new(Provider::YF, "EUR")
        ]
    );
    assert_eq!(draft.assets[1].asset_class_override, Some(AssetClass::Cash));
}

#[test]
fn a_zero_price_is_no_manual_price() {
    // GIVEN an asset whose imported price is zero,
    // WHEN it is mapped,
    // THEN it has no manual price, so a provider price can be required instead.
    let mut zero = asset("VWCE");
    zero["price"] = json!("0");

    let draft = from_payload(&import_document(vec![zero]), Uuid::nil(), Timestamp::now()).unwrap();

    assert_eq!(draft.aggregate.assets[0].manual_price, None);
}

#[test]
fn reports_every_malformed_field_at_its_aggregate_path() {
    // GIVEN a document with a malformed quantity, a missing target and a bad fee type,
    // WHEN it is mapped,
    // THEN each problem is reported at its own path and nothing is built.
    let mut bad = asset("VWCE");
    bad["qty"] = json!("many");
    bad.as_object_mut().unwrap().remove("targetWeight");
    let mut payload = import_document(vec![bad]);
    payload["fees"] = json!({"feeStructure": {"type": "bogus"}});

    assert_eq!(
        issue_paths(&payload),
        [
            "portfolios[0].fees.feeStructure.type",
            "portfolios[0].assets[0].quantity",
            "portfolios[0].assets[0].targetWeight"
        ]
    );
}

#[test]
fn rejects_negative_numbers_and_non_object_documents() {
    // GIVEN a negative price and a document that is not an object,
    // WHEN they are mapped,
    // THEN both are rejected.
    let mut negative = asset("VWCE");
    negative["price"] = json!("-1");

    assert_eq!(
        issue_paths(&import_document(vec![negative])),
        ["portfolios[0].assets[0].manualPrice"]
    );
    assert_eq!(issue_paths(&json!([])), ["portfolios[0]"]);
}

#[test]
fn a_document_without_a_name_gets_a_default_name() {
    // GIVEN a valid document that carries no name,
    // WHEN it is mapped,
    // THEN the aggregate gets the default imported name.
    let payload = json!({"quoteCcy": "usd", "assets": []});

    let draft = from_payload(&payload, Uuid::nil(), Timestamp::now()).unwrap();

    assert_eq!(draft.aggregate.name, "Imported portfolio");
}

#[test]
fn only_unheld_unresolved_assets_can_be_dropped() {
    // GIVEN a draft with a held and an unheld asset,
    // WHEN synchronization reports each as an unknown asset,
    // THEN only the unheld one is droppable, and a held one makes the set undroppable.
    let mut unheld = asset("GONE");
    unheld["qty"] = json!("0");
    let draft = from_payload(
        &import_document(vec![asset("HELD"), unheld]),
        Uuid::nil(),
        Timestamp::now(),
    )
    .unwrap();
    let unresolved = |index: usize| crate::app::commands::sync_portfolios_v2::ValidationIssue {
        path: asset_path(index).field("asset"),
        message: "is not a known asset",
    };
    let error = |indexes: &[usize]| crate::app::commands::sync_portfolios_v2::ValidationError {
        issues: indexes.iter().map(|index| unresolved(*index)).collect(),
    };

    assert_eq!(
        draft.droppable_unheld_assets(&error(&[1])),
        Some([1].into_iter().collect())
    );
    assert_eq!(draft.droppable_unheld_assets(&error(&[0, 1])), None);
}
