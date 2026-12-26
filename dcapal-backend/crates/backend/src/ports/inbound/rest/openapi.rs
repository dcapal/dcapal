use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use serde_json::{Map, Value};
use utoipa::openapi::OpenApi;

use crate::AppContext;

/// Converts the generated OpenAPI document to JSON and applies repository schema fixes.
pub fn openapi_value(openapi: &OpenApi) -> Result<Value> {
    let mut value = serde_json::to_value(openapi)?;
    inline_import_portfolio_request_schema(&mut value);
    Ok(value)
}

/// Serves the checked-in OpenAPI representation through the REST application.
pub async fn get_openapi_json(State(ctx): State<AppContext>) -> Response {
    Json(ctx.openapi_value.clone()).into_response()
}

/// Serializes an OpenAPI document with a trailing newline for stable diffs.
pub fn openapi_json(openapi: &OpenApi) -> Result<String> {
    let mut json = serde_json::to_string_pretty(&openapi_value(openapi)?)?;
    json.push('\n');
    Ok(json)
}

/// Writes the OpenAPI document through a temporary file to avoid partial output.
pub fn write_openapi_to_file(openapi: &OpenApi, output: &Path) -> Result<()> {
    let json = openapi_json(openapi)?;
    write_file_atomically(output, &json)
}

fn write_file_atomically(path: &Path, content: &str) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .with_context(|| format!("failed creating output directory {}", parent.display()))?;

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("openapi.json");
    let tmp_path: PathBuf = parent.join(format!("{file_name}.tmp"));

    fs::write(&tmp_path, content)
        .with_context(|| format!("failed writing temporary file {}", tmp_path.display()))?;
    fs::rename(&tmp_path, path).with_context(|| {
        format!(
            "failed moving temporary file {} to {}",
            tmp_path.display(),
            path.display()
        )
    })?;

    Ok(())
}

fn inline_import_portfolio_request_schema(openapi: &mut Value) {
    // Some OpenAPI consumers do not resolve local `$defs` references in an
    // inline request body, so publish the portfolio schema as a self-contained object.
    let schema_path =
        "/paths/~1import~1portfolio/post/requestBody/content/application~1json/schema";
    let request_schema = openapi
        .pointer_mut(schema_path)
        .unwrap_or_else(|| panic!("missing OpenAPI schema path: {schema_path}"));

    let mut schema = super::handlers::import::portfolio::PORTFOLIO_JSON_SCHEMA.clone();
    let definitions = schema
        .get("$defs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    if let Some(schema_object) = schema.as_object_mut() {
        schema_object.remove("$defs");
    }

    inline_local_schema_refs(&mut schema, &definitions, &mut HashSet::new());
    *request_schema = schema;
}

fn inline_local_schema_refs(
    value: &mut Value,
    definitions: &Map<String, Value>,
    active_definitions: &mut HashSet<String>,
) {
    // Track the current reference chain so a recursive schema cannot recurse forever.
    let local_reference = value
        .as_object()
        .and_then(|object| object.get("$ref"))
        .and_then(Value::as_str)
        .and_then(|reference| reference.strip_prefix("#/$defs/"))
        .map(str::to_owned);

    if let Some(name) = local_reference {
        if let Some(definition) = definitions.get(&name)
            && active_definitions.insert(name.clone())
        {
            let mut replacement = definition.clone();
            inline_local_schema_refs(&mut replacement, definitions, active_definitions);
            active_definitions.remove(&name);
            *value = replacement;
        }
        return;
    }

    match value {
        Value::Array(items) => {
            for item in items {
                inline_local_schema_refs(item, definitions, active_definitions);
            }
        }
        Value::Object(object) => {
            for child in object.values_mut() {
                inline_local_schema_refs(child, definitions, active_definitions);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use utoipa::openapi::RefOr;

    use super::*;

    #[test]
    fn includes_expected_paths() {
        let (_, openapi) = super::super::build_openapi_router();
        let paths = &openapi.paths.paths;

        for expected in [
            "/",
            "/assets/fiat",
            "/assets/crypto",
            "/assets/search",
            "/assets/chart/{symbol}",
            "/price/{asset}",
            "/import/portfolio",
            "/import/portfolio/{id}",
            "/v1/sync/portfolios",
            "/v2/sync/portfolios",
            "/markets/v2/assets/lookup",
            "/markets/v2/assets/{provider}/search",
            "/markets/v2/prices",
            "/markets/v2/fx",
        ] {
            assert!(paths.contains_key(expected), "missing path {expected}");
        }
    }

    #[test]
    fn chart_query_params_are_camel_case() {
        let (_, openapi) = super::super::build_openapi_router();
        let op = openapi
            .paths
            .paths
            .get("/assets/chart/{symbol}")
            .and_then(|path_item| path_item.get.as_ref())
            .expect("missing GET chart operation");

        let param_names: Vec<String> = op
            .parameters
            .as_ref()
            .expect("missing chart params")
            .iter()
            .filter_map(|parameter| match parameter {
                RefOr::T(parameter) => Some(parameter.name.clone()),
                RefOr::Ref(_) => None,
            })
            .collect();

        assert!(param_names.contains(&"startPeriod".to_string()));
        assert!(param_names.contains(&"endPeriod".to_string()));
        assert!(!param_names.contains(&"start_period".to_string()));
        assert!(!param_names.contains(&"end_period".to_string()));
    }

    #[test]
    fn serialization_is_deterministic_for_same_document() {
        let (_, openapi) = super::super::build_openapi_router();

        let first = openapi_json(&openapi).expect("serialize openapi");
        let second = openapi_json(&openapi).expect("serialize openapi");

        assert_eq!(first, second);
    }

    #[test]
    fn search_response_schema_is_typed() {
        let (_, openapi) = super::super::build_openapi_router();
        let operation = openapi
            .paths
            .paths
            .get("/assets/search")
            .and_then(|path_item| path_item.get.as_ref())
            .expect("missing GET /assets/search operation");

        let schema_ref = response_schema_ref(
            operation
                .responses
                .responses
                .get("200")
                .expect("missing 200 response"),
        )
        .expect("missing search response schema ref");

        assert_eq!(schema_ref, "#/components/schemas/YahooSearchResponse");
    }

    #[test]
    fn chart_response_schema_is_typed() {
        let (_, openapi) = super::super::build_openapi_router();
        let operation = openapi
            .paths
            .paths
            .get("/assets/chart/{symbol}")
            .and_then(|path_item| path_item.get.as_ref())
            .expect("missing GET /assets/chart/{symbol} operation");

        let schema_ref = response_schema_ref(
            operation
                .responses
                .responses
                .get("200")
                .expect("missing 200 response"),
        )
        .expect("missing chart response schema ref");

        assert_eq!(schema_ref, "#/components/schemas/YahooChartResponse");
    }

    #[test]
    fn import_portfolio_request_schema_is_inlined_from_json_schema() {
        let (_, openapi) = super::super::build_openapi_router();
        let openapi = openapi_value(&openapi).expect("serialize openapi");

        let schema = openapi
            .pointer("/paths/~1import~1portfolio/post/requestBody/content/application~1json/schema")
            .expect("missing POST /import/portfolio request schema");

        assert!(schema.get("$ref").is_none(), "schema should be inlined");
        assert_eq!(schema.get("type").and_then(Value::as_str), Some("object"));
        assert!(schema.get("properties").is_some());

        assert!(schema.get("$defs").is_none());
        assert_no_local_schema_refs(schema);
    }

    #[test]
    fn v1_schemas_document_legacy_aliases_and_canonical_outputs() {
        // GIVEN the generated v1 OpenAPI document, WHEN compatibility schemas are inspected,
        // THEN requests document accepted aliases and responses document canonical spellings.
        let (_, openapi) = super::super::build_openapi_router();
        let openapi = openapi_value(&openapi).expect("serialize openapi");

        let request_asset = &openapi["components"]["schemas"]["PortfolioAssetRequest"];
        assert_enum_contains(
            &request_asset["properties"]["provider"],
            &["DCAPal", "Kraken", "YF", "Yahoo"],
        );
        assert_enum_contains(
            &request_asset["properties"]["aclass"],
            &[
                "EQUITY",
                "BOND",
                "CURRENCY",
                "CASH",
                "CRYPTO",
                "COMMODITY",
                "OTHER",
            ],
        );
        assert!(
            request_asset["properties"]["provider"]["description"]
                .as_str()
                .expect("provider description")
                .contains("case-insensitive")
        );

        let response_asset = &openapi["components"]["schemas"]["PortfolioAssetResponse"];
        assert_enum_contains(&response_asset["properties"]["provider"], &["DCAPal", "YF"]);
        assert_enum_contains(
            &response_asset["properties"]["aclass"],
            &["EQUITY", "BOND", "CURRENCY", "CRYPTO", "COMMODITY", "OTHER"],
        );

        let sync = &openapi["paths"]["/v1/sync/portfolios"]["post"];
        assert!(sync["responses"].get("200").is_some());
        assert!(sync["responses"].get("400").is_some());

        let import = &openapi["paths"]["/import/portfolio"]["post"];
        assert!(import["responses"].get("201").is_some());
        assert!(import["responses"].get("400").is_some());
    }

    #[test]
    fn v2_schema_documents_canonical_values_and_error_responses() {
        // GIVEN the generated v2 OpenAPI document, WHEN its aggregate and
        // error schemas are inspected, THEN decimal fields are strings,
        // nullable overrides are explicit, and every public failure status is
        // represented by the structured error envelope.
        let (_, openapi) = super::super::build_openapi_router();
        let openapi = openapi_value(&openapi).expect("serialize openapi");

        let sync = &openapi["paths"]["/v2/sync/portfolios"]["post"];
        assert!(sync["responses"].get("200").is_some());
        assert!(sync["responses"].get("400").is_some());
        assert!(sync["responses"].get("403").is_some());
        assert!(sync["responses"].get("409").is_some());
        assert!(sync["responses"].get("500").is_some());
        assert!(sync["responses"].get("502").is_some());

        let request = &openapi["components"]["schemas"]["PortfolioAssetV2Request"];
        assert_eq!(request["properties"]["quantity"]["type"], "string");
        assert!(
            request["properties"]["aclassOverride"]["type"]
                .as_array()
                .expect("nullable override type")
                .iter()
                .any(|value| value == "null")
        );
        assert_enum_contains(
            &openapi["components"]["schemas"]["AssetRefV2"]["properties"]["provider"],
            &["yf", "kraken"],
        );
        assert_eq!(
            openapi["components"]["schemas"]["SyncPortfoliosV2Request"]["properties"]["schemaVersion"]
                ["minimum"],
            2
        );
        assert_eq!(
            openapi["components"]["schemas"]["SyncPortfoliosV2Request"]["properties"]["schemaVersion"]
                ["maximum"],
            2
        );
    }

    #[test]
    fn v2_asset_lookup_documents_query_and_response_contract() {
        // GIVEN the generated OpenAPI document, WHEN the v2 asset lookup operation is
        // inspected, THEN it takes a repeatable `asset` query parameter and documents the
        // `assets`/`notFound` response plus structured 400 and 500 errors.
        let (_, openapi) = super::super::build_openapi_router();
        let openapi = openapi_value(&openapi).expect("serialize openapi");

        let operation = &openapi["paths"]["/markets/v2/assets/lookup"]["get"];
        let asset_param = operation["parameters"]
            .as_array()
            .expect("lookup parameters")
            .iter()
            .find(|parameter| parameter["name"] == "asset")
            .expect("missing asset query parameter");
        assert_eq!(asset_param["in"], "query");
        assert_eq!(asset_param["schema"]["type"], "array");

        assert!(operation["responses"].get("200").is_some());
        assert!(operation["responses"].get("400").is_some());
        assert!(operation["responses"].get("500").is_some());

        let response = &openapi["components"]["schemas"]["LookupAssetsV2Response"];
        assert!(response["properties"].get("assets").is_some());
        assert!(response["properties"].get("notFound").is_some());
        assert_enum_contains(
            &openapi["components"]["schemas"]["AssetRefV2"]["properties"]["provider"],
            &["yf", "kraken"],
        );
    }

    /// GIVEN the generated OpenAPI document,
    /// WHEN the v2 search, prices and FX operations are inspected,
    /// THEN their parameters, structured error responses, provenance fields and
    /// camel-case enums (outcome, status, source, synthetic) are documented, and prices
    /// and rates are strings.
    #[test]
    fn v2_market_data_documents_provenance_and_failures() {
        let (_, openapi) = super::super::build_openapi_router();
        let openapi = openapi_value(&openapi).expect("serialize openapi");
        let schemas = &openapi["components"]["schemas"];

        let search = &openapi["paths"]["/markets/v2/assets/{provider}/search"]["get"];
        let names = search["parameters"]
            .as_array()
            .expect("search parameters")
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(names.contains(&"provider") && names.contains(&"query"));
        for status in ["200", "400", "429", "500"] {
            assert!(search["responses"].get(status).is_some(), "search {status}");
        }
        assert_enum_contains(
            &schemas["SearchOutcomeV2"],
            &["usable", "empty", "providerError", "malformed"],
        );
        assert_enum_contains(
            &schemas["PriceAvailabilityV2"],
            &["available", "unavailable", "unknown"],
        );

        let prices = &openapi["paths"]["/markets/v2/prices"]["get"];
        assert!(prices["responses"].get("400").is_some());
        assert_enum_contains(
            &schemas["QuoteStatusV2"],
            &[
                "usable",
                "unavailable",
                "providerError",
                "malformed",
                "pending",
                "busy",
            ],
        );
        assert_enum_contains(&schemas["QuoteSourceV2"], &["provider", "lastKnown"]);
        let price = &schemas["PriceV2"]["properties"];
        for field in [
            "provider",
            "currency",
            "price",
            "observedAt",
            "fetchedAt",
            "source",
            "status",
            "error",
        ] {
            assert!(price.get(field).is_some(), "PriceV2.{field}");
        }
        assert_eq!(price["observedAt"]["format"], "date-time");

        let fx = &openapi["paths"]["/markets/v2/fx"]["get"];
        assert!(fx["responses"].get("400").is_some());
        assert_enum_contains(
            &schemas["SyntheticV2"],
            &["none", "inverse", "triangulated"],
        );
        assert!(
            schemas["FxRateV2Response"]["properties"]
                .get("legs")
                .is_some()
        );
    }

    fn assert_enum_contains(schema: &Value, expected: &[&str]) {
        let actual = schema["enum"]
            .as_array()
            .expect("schema enum")
            .iter()
            .map(|value| value.as_str().expect("string enum value"))
            .collect::<Vec<_>>();

        for value in expected {
            assert!(actual.contains(value), "missing enum value {value}");
        }
    }

    fn assert_no_local_schema_refs(value: &Value) {
        match value {
            Value::Array(items) => {
                for item in items {
                    assert_no_local_schema_refs(item);
                }
            }
            Value::Object(object) => {
                if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                    assert!(
                        !reference.starts_with("#/$defs/"),
                        "unexpected local schema reference: {reference}"
                    );
                }
                for child in object.values() {
                    assert_no_local_schema_refs(child);
                }
            }
            _ => {}
        }
    }

    fn response_schema_ref(response: &RefOr<utoipa::openapi::Response>) -> Option<String> {
        let response = match response {
            RefOr::Ref(_) => return None,
            RefOr::T(r) => r,
        };

        let json_content = match response.content.get("application/json")? {
            RefOr::T(content) => content,
            RefOr::Ref(_) => return None,
        };
        let schema = json_content.schema.as_ref()?;

        match schema {
            RefOr::Ref(r) => Some(r.ref_location.clone()),
            RefOr::T(_) => None,
        }
    }
}
