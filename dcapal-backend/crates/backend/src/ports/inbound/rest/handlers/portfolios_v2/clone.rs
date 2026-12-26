//! `POST /v2/portfolios/{id}/clone`: saves an independent copy of a Portfolio.

use axum::{
    Json,
    extract::{Path, State},
    response::{IntoResponse, Response},
};
use hyper::StatusCode;
use jiff::Timestamp;
use tracing::info;
use uuid::Uuid;

use crate::{
    AppContext,
    app::commands::clone_portfolio_v2::ClonePortfolioV2Command,
    infra::claim::Claims,
    ports::inbound::rest::{
        error::V2HttpError,
        types::{
            portfolios_v2::clone::ClonePortfolioV2Path, sync_portfolios_v2::PortfolioV2Response,
            v2_common::V2ErrorResponse,
        },
    },
};

/// Saves a copy of one of the authenticated user's Portfolios under a new identity.
#[utoipa::path(
    post,
    path = "/portfolios/{id}/clone",
    operation_id = "clone_portfolio_v2",
    params(
        ClonePortfolioV2Path,
        ("Authorization" = String, Header, description = "Bearer JWT token")
    ),
    responses(
        (status = 201, description = "Independent copy of the Portfolio", body = PortfolioV2Response),
        (status = 400, description = "The stored Portfolio cannot be copied as valid", body = V2ErrorResponse),
        (status = 403, description = "Portfolio ownership violation", body = V2ErrorResponse),
        (status = 404, description = "The Portfolio does not exist or is deleted", body = V2ErrorResponse),
        (status = 409, description = "Serialization conflict", body = V2ErrorResponse),
        (status = 502, description = "Asset provider unavailable", body = V2ErrorResponse),
        (status = 500, description = "Portfolio clone failure", body = V2ErrorResponse)
    )
)]
pub async fn clone_portfolio(
    Path(path): Path<ClonePortfolioV2Path>,
    State(ctx): State<AppContext>,
    claims: Claims,
) -> Result<Response, V2HttpError> {
    info!(
        "Cloning v2 portfolio {} for user_id: {}.",
        path.id, claims.sub
    );
    let command = ClonePortfolioV2Command::try_new(
        claims.sub,
        path.id,
        Uuid::now_v7(),
        Timestamp::now(),
        ctx.repos.portfolio.as_ref(),
        ctx.services.asset.as_ref(),
    )
    .await?;
    let portfolio = ctx.services.portfolio.clone_portfolio_v2(command).await?;
    Ok((
        StatusCode::CREATED,
        Json(PortfolioV2Response::from(portfolio)),
    )
        .into_response())
}
