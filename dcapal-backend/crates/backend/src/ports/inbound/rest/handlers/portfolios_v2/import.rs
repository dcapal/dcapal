//! `POST /v2/portfolios/import`: saves an Imported portfolio as a new Portfolio.

use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use hyper::StatusCode;
use jiff::Timestamp;
use tracing::info;
use uuid::Uuid;

use crate::{
    AppContext,
    app::commands::import_portfolio_v2::{ImportDependencies, ImportPortfolioV2Command},
    infra::claim::Claims,
    ports::inbound::rest::{
        error::V2HttpError,
        types::{
            portfolios_v2::import::ImportPortfolioV2Request,
            sync_portfolios_v2::PortfolioV2Response, v2_common::V2ErrorResponse,
        },
    },
};

/// Saves an Imported portfolio as a new Portfolio of the authenticated user.
#[utoipa::path(
    post,
    path = "/portfolios/import",
    operation_id = "import_portfolio_v2",
    params(("Authorization" = String, Header, description = "Bearer JWT token")),
    request_body = ImportPortfolioV2Request,
    responses(
        (status = 201, description = "Portfolio created from the import", body = PortfolioV2Response),
        (status = 400, description = "The import cannot become a valid Portfolio", body = V2ErrorResponse),
        (status = 404, description = "The import does not exist or has expired", body = V2ErrorResponse),
        (status = 409, description = "Serialization conflict", body = V2ErrorResponse),
        (status = 502, description = "Asset or price provider unavailable", body = V2ErrorResponse),
        (status = 500, description = "Portfolio import failure", body = V2ErrorResponse)
    )
)]
pub async fn import_portfolio(
    State(ctx): State<AppContext>,
    claims: Claims,
    Json(request): Json<ImportPortfolioV2Request>,
) -> Result<Response, V2HttpError> {
    info!("Importing a v2 portfolio for user_id: {}.", claims.sub);
    let command = ImportPortfolioV2Command::try_new(
        claims.sub,
        &request.import_id,
        Uuid::now_v7(),
        Timestamp::now(),
        ImportDependencies {
            imported: ctx.repos.imported.as_ref(),
            portfolios: ctx.repos.portfolio.as_ref(),
            assets: ctx.services.asset.as_ref(),
            market_data: ctx.services.mkt_data.as_ref(),
        },
    )
    .await?;
    let portfolio = ctx.services.portfolio.import_portfolio_v2(command).await?;
    Ok((
        StatusCode::CREATED,
        Json(PortfolioV2Response::from(portfolio)),
    )
        .into_response())
}
