//! Wire types of `POST /v2/portfolios/{id}/clone`.

use serde::Deserialize;
use utoipa::IntoParams;
use uuid::Uuid;

/// Path parameters identifying the Portfolio to clone.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Path)]
pub struct ClonePortfolioV2Path {
    /// The Portfolio to copy; it must belong to the authenticated user.
    pub id: Uuid,
}
