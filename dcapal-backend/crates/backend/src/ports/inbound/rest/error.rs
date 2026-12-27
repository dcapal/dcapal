use axum::http::StatusCode;
use axum::{
    Json,
    response::{IntoResponse, Response},
};

use crate::{
    app::{
        commands::{
            clone_portfolio_v2::ClonePortfolioV2CommandError,
            import_portfolio_v2::ImportPortfolioV2CommandError,
            lookup_assets::LookupAssetsCommandError, market_quotes::MarketCommandError,
            sync_portfolios_v2::SyncPortfoliosV2CommandError,
        },
        services::{asset_search::AssetSearchServiceError, portfolio::PortfolioServiceError},
    },
    error::{DcaError, ErrorChain},
    ports::{
        inbound::rest::types::v2_common::{
            V2ErrorResponse, V2FieldError, V2ValidationError, VALIDATION_CODE,
        },
        outbound::repository::asset::AssetDirectoryError,
    },
};

const OWNERSHIP_CODE: &str = "ownership_error";
const OWNERSHIP_MESSAGE: &str = "The Portfolio does not belong to the authenticated user.";
const OWNERSHIP_FIELD_MESSAGE: &str = "the resource does not belong to the authenticated user";
const CONFLICT_CODE: &str = "serialization_conflict";
const CONFLICT_MESSAGE: &str =
    "The Portfolio changed while it was being synchronized; retry the request.";
const INTERNAL_CODE: &str = "internal_error";
const INTERNAL_MESSAGE: &str = "The Portfolio could not be synchronized.";
const LOOKUP_INVALID_MESSAGE: &str = "The asset lookup request is invalid.";
const ASSET_INTERNAL_MESSAGE: &str = "The assets could not be resolved.";
const MARKET_INVALID_MESSAGE: &str = "The market-data request is invalid.";
const MARKET_INTERNAL_MESSAGE: &str = "The market data could not be read.";
const NOT_FOUND_CODE: &str = "not_found";
const IMPORT_NOT_FOUND_MESSAGE: &str = "The imported Portfolio does not exist or has expired.";
const CLONE_NOT_FOUND_MESSAGE: &str = "The Portfolio to clone does not exist.";
const RATE_LIMITED_CODE: &str = "rate_limited";
const RATE_LIMITED_MESSAGE: &str = "The provider rate limit is exhausted; retry later.";
const PROVIDER_UNAVAILABLE_CODE: &str = "provider_unavailable";
const PROVIDER_UNAVAILABLE_MESSAGE: &str =
    "An asset provider is unavailable; retry the request later.";

/// Errors emitted by the v2 HTTP boundary.
#[derive(Debug, thiserror::Error)]
pub enum V2HttpError {
    #[error("v2 validation failed")]
    Validation(#[from] V2ValidationError),
    #[error("v2 command construction failed")]
    Command(#[from] SyncPortfoliosV2CommandError),
    #[error("v2 Portfolio import failed")]
    ImportCommand(#[from] ImportPortfolioV2CommandError),
    #[error("v2 Portfolio clone failed")]
    CloneCommand(#[from] ClonePortfolioV2CommandError),
    #[error("v2 Portfolio synchronization failed")]
    Service(#[from] PortfolioServiceError),
    #[error("v2 asset lookup request is invalid")]
    LookupCommand(#[from] LookupAssetsCommandError),
    #[error("v2 asset directory failed")]
    Asset(#[from] AssetDirectoryError),
    #[error("v2 market-data request is invalid")]
    MarketCommand(#[from] MarketCommandError),
    #[error("v2 asset search failed")]
    Search(#[from] AssetSearchServiceError),
    #[error("v2 market data could not be read")]
    MarketData(#[from] DcaError),
}

/// Builds a response with the given code, message and field-level errors.
fn plain(
    status: StatusCode,
    code: &str,
    message: &str,
    errors: Vec<V2FieldError>,
) -> (StatusCode, V2ErrorResponse) {
    (
        status,
        V2ErrorResponse {
            code: code.to_string(),
            message: message.to_string(),
            errors,
        },
    )
}

fn provider_unavailable() -> (StatusCode, V2ErrorResponse) {
    plain(
        StatusCode::BAD_GATEWAY,
        PROVIDER_UNAVAILABLE_CODE,
        PROVIDER_UNAVAILABLE_MESSAGE,
        Vec::new(),
    )
}

fn asset_internal() -> (StatusCode, V2ErrorResponse) {
    plain(
        StatusCode::INTERNAL_SERVER_ERROR,
        INTERNAL_CODE,
        ASSET_INTERNAL_MESSAGE,
        Vec::new(),
    )
}

/// Builds the generic 500 response of a failed Portfolio operation.
///
/// Shared by synchronization, import and clone, so the body always carries the
/// synchronization wording of `INTERNAL_MESSAGE`, even for an import or clone
/// that failed while reading storage or market data.
fn portfolio_internal() -> (StatusCode, V2ErrorResponse) {
    plain(
        StatusCode::INTERNAL_SERVER_ERROR,
        INTERNAL_CODE,
        INTERNAL_MESSAGE,
        Vec::new(),
    )
}

/// Builds the 403 response for a resource of another user, naming `field`.
fn ownership(field: String) -> (StatusCode, V2ErrorResponse) {
    plain(
        StatusCode::FORBIDDEN,
        OWNERSHIP_CODE,
        OWNERSHIP_MESSAGE,
        vec![V2FieldError {
            field,
            message: OWNERSHIP_FIELD_MESSAGE.to_string(),
        }],
    )
}

/// Builds the response of a failed v2 synchronization command.
fn sync_command_response(error: SyncPortfoliosV2CommandError) -> (StatusCode, V2ErrorResponse) {
    match error {
        SyncPortfoliosV2CommandError::Validation(error) => (
            StatusCode::BAD_REQUEST,
            V2ValidationError::from(error).response(),
        ),
        SyncPortfoliosV2CommandError::Ownership(location) => {
            ownership(location.field_path().render())
        }
        SyncPortfoliosV2CommandError::ProviderUnavailable(_) => provider_unavailable(),
        SyncPortfoliosV2CommandError::Directory(_) => asset_internal(),
        SyncPortfoliosV2CommandError::Repository(_) => portfolio_internal(),
    }
}

/// Builds the response of a failed Portfolio import.
fn import_command_response(error: ImportPortfolioV2CommandError) -> (StatusCode, V2ErrorResponse) {
    match error {
        ImportPortfolioV2CommandError::NotFound => plain(
            StatusCode::NOT_FOUND,
            NOT_FOUND_CODE,
            IMPORT_NOT_FOUND_MESSAGE,
            Vec::new(),
        ),
        ImportPortfolioV2CommandError::Validation(error) => (
            StatusCode::BAD_REQUEST,
            V2ValidationError::from(error).response(),
        ),
        ImportPortfolioV2CommandError::Sync(error) => sync_command_response(error),
        ImportPortfolioV2CommandError::PriceProviderUnavailable(_) => provider_unavailable(),
        ImportPortfolioV2CommandError::Storage(_)
        | ImportPortfolioV2CommandError::MarketData(_) => portfolio_internal(),
    }
}

/// Builds the response of a failed Portfolio clone.
fn clone_command_response(error: ClonePortfolioV2CommandError) -> (StatusCode, V2ErrorResponse) {
    match error {
        ClonePortfolioV2CommandError::NotFound => plain(
            StatusCode::NOT_FOUND,
            NOT_FOUND_CODE,
            CLONE_NOT_FOUND_MESSAGE,
            Vec::new(),
        ),
        ClonePortfolioV2CommandError::Ownership => ownership("id".to_string()),
        ClonePortfolioV2CommandError::Repository(_) => portfolio_internal(),
        ClonePortfolioV2CommandError::Sync(error) => sync_command_response(error),
    }
}

impl IntoResponse for V2HttpError {
    fn into_response(self) -> Response {
        // Rendered up front because matching consumes the error; only server errors log it.
        let chain = ErrorChain(&self).to_string();
        let (status, body) = match self {
            Self::Validation(error) => (StatusCode::BAD_REQUEST, error.response()),
            Self::Command(error) => sync_command_response(error),
            Self::ImportCommand(error) => import_command_response(error),
            Self::CloneCommand(error) => clone_command_response(error),
            Self::Service(PortfolioServiceError::Asset(_)) | Self::Asset(_) => asset_internal(),
            Self::Service(PortfolioServiceError::CannotUpdate(_)) => {
                ownership("portfolios".to_string())
            }
            Self::Service(PortfolioServiceError::Conflict(_)) => plain(
                StatusCode::CONFLICT,
                CONFLICT_CODE,
                CONFLICT_MESSAGE,
                Vec::new(),
            ),
            Self::LookupCommand(error) => {
                let (field, message) = match error {
                    LookupAssetsCommandError::Invalid { index, reason } => {
                        (format!("asset[{index}]"), reason.to_string())
                    }
                    other => ("asset".to_string(), other.to_string()),
                };
                plain(
                    StatusCode::BAD_REQUEST,
                    VALIDATION_CODE,
                    LOOKUP_INVALID_MESSAGE,
                    vec![V2FieldError { field, message }],
                )
            }
            Self::MarketCommand(error) => plain(
                StatusCode::BAD_REQUEST,
                VALIDATION_CODE,
                MARKET_INVALID_MESSAGE,
                vec![V2FieldError {
                    field: error.field().to_string(),
                    message: error.to_string(),
                }],
            ),
            Self::Search(AssetSearchServiceError::RateLimited) => plain(
                StatusCode::TOO_MANY_REQUESTS,
                RATE_LIMITED_CODE,
                RATE_LIMITED_MESSAGE,
                Vec::new(),
            ),
            Self::Search(AssetSearchServiceError::Storage(_)) | Self::MarketData(_) => plain(
                StatusCode::INTERNAL_SERVER_ERROR,
                INTERNAL_CODE,
                MARKET_INTERNAL_MESSAGE,
                Vec::new(),
            ),
            Self::Service(_) => portfolio_internal(),
        };

        if status.is_server_error() {
            tracing::error!(%status, error = %chain, "v2 request failed");
        }
        (status, Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::sync_portfolios_v2::{FieldPath, OwnershipLocation};
    use crate::ports::outbound::repository::portfolio::PortfolioRepositoryError;

    async fn response_body(error: V2HttpError) -> (StatusCode, serde_json::Value) {
        let response = error.into_response();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("structured v2 response body");
        let body = serde_json::from_slice(&body).expect("structured v2 response");
        (status, body)
    }

    #[tokio::test]
    async fn validation_is_a_structured_bad_request() {
        // GIVEN an application validation issue, WHEN the v2 boundary adapts
        // it, THEN the rendered nested field path is retained in the 400 body.
        let validation = crate::app::commands::sync_portfolios_v2::ValidationError::single(
            FieldPath::root().field("portfolios").index(0).field("name"),
            "must not be empty",
        );
        let (status, body) = response_body(V2HttpError::Command(
            SyncPortfoliosV2CommandError::Validation(validation),
        ))
        .await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "validation_error");
        assert_eq!(body["errors"][0]["field"], "portfolios[0].name");
    }

    #[tokio::test]
    async fn lookup_validation_points_at_the_offending_asset() {
        // GIVEN an invalid asset reference at index 2, WHEN the lookup command error is
        // adapted, THEN the 400 body names `asset[2]` with the reason.
        let (status, body) = response_body(V2HttpError::LookupCommand(
            LookupAssetsCommandError::Invalid {
                index: 2,
                reason: "provider must be one of yf, kraken",
            },
        ))
        .await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "validation_error");
        assert_eq!(body["errors"][0]["field"], "asset[2]");
        assert_eq!(
            body["errors"][0]["message"],
            "provider must be one of yf, kraken"
        );

        let (status, body) = response_body(V2HttpError::LookupCommand(
            LookupAssetsCommandError::TooMany,
        ))
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["errors"][0]["field"], "asset");
    }

    #[tokio::test]
    async fn asset_failures_keep_distinct_statuses() {
        // GIVEN a provider outage raised by the sync command and a directory
        // failure raised by the sync command, by onboarding, or by the lookup endpoint,
        // WHEN each is adapted,
        // THEN the outage is 502 provider_unavailable and directory failures are 500.
        use crate::ports::outbound::adapter::AssetProviderError;

        let (status, body) = response_body(V2HttpError::Command(
            SyncPortfoliosV2CommandError::ProviderUnavailable(AssetProviderError::Malformed(
                "x".into(),
            )),
        ))
        .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(body["code"], PROVIDER_UNAVAILABLE_CODE);

        let failures = [
            V2HttpError::Command(SyncPortfoliosV2CommandError::Directory(
                AssetDirectoryError::CorruptData("x".into()),
            )),
            V2HttpError::Service(PortfolioServiceError::Asset(
                AssetDirectoryError::CorruptData("x".into()),
            )),
            V2HttpError::Asset(AssetDirectoryError::CorruptData("x".into())),
        ];
        for failure in failures {
            let (status, body) = response_body(failure).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(body["code"], INTERNAL_CODE);
        }
    }

    #[tokio::test]
    async fn conflict_and_internal_errors_keep_distinct_statuses() {
        // GIVEN persistence failures at the v2 boundary, WHEN they are adapted,
        // THEN serialization conflicts remain retryable while other failures
        // remain internal errors.
        let (status, body) = response_body(V2HttpError::Service(PortfolioServiceError::Conflict(
            PortfolioRepositoryError::CorruptData("x".into()),
        )))
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["code"], CONFLICT_CODE);

        let (status, body) = response_body(V2HttpError::Service(
            PortfolioServiceError::Repository(PortfolioRepositoryError::CorruptData("x".into())),
        ))
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["code"], INTERNAL_CODE);
    }

    #[tokio::test]
    async fn ownership_errors_include_the_offending_field_path() {
        // GIVEN an ownership error for the second submitted Portfolio, WHEN the
        // v2 HTTP boundary converts it, THEN it returns 403 and preserves that
        // path in the structured error body.
        let (status, body) = response_body(V2HttpError::Command(
            SyncPortfoliosV2CommandError::Ownership(OwnershipLocation::Portfolio { index: 1 }),
        ))
        .await;

        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["code"], "ownership_error");
        assert_eq!(body["errors"][0]["field"], "portfolios[1].id");
    }

    #[tokio::test]
    async fn repository_ownership_conflicts_are_forbidden_at_portfolios() {
        // GIVEN the repository refused to update a Portfolio of another user,
        // WHEN the v2 HTTP boundary converts it,
        // THEN it returns 403 ownership_error naming `portfolios`.
        let (status, body) = response_body(V2HttpError::Service(
            PortfolioServiceError::CannotUpdate(PortfolioRepositoryError::CannotUpdate),
        ))
        .await;

        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["code"], "ownership_error");
        assert_eq!(body["errors"][0]["field"], "portfolios");
    }
}
