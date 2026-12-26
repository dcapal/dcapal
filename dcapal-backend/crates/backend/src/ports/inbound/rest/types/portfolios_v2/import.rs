//! Wire types of `POST /v2/portfolios/import`.

use serde::Deserialize;
use utoipa::ToSchema;

/// Names the Imported portfolio to save as a new Portfolio.
#[derive(Debug, Deserialize, ToSchema, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportPortfolioV2Request {
    /// The identifier returned by `POST /import/portfolio`.
    pub import_id: String,
}
