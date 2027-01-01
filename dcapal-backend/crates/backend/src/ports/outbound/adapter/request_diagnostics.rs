//! Logging for failed provider HTTP requests.

use std::{error::Error, fmt::Display};

use tracing::warn;

use crate::error::ErrorChain;

/// Returns the request URL without its query parameters.
pub(super) fn url_without_query(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

/// Logs a provider failure with its endpoint and reason.
pub(super) fn log_provider_request_failure(provider: &str, url: &str, reason: impl Display) {
    warn!(provider, endpoint = url_without_query(url), cause = %reason, "Provider request failed");
}

/// Logs a provider failure with its original cause chain.
fn log_provider_error_chain(provider: &str, url: &str, error: &(dyn Error + 'static)) {
    log_provider_request_failure(provider, url, ErrorChain(error));
}

/// Logs a failed price response while skipping expected missing prices.
pub(super) fn log_provider_price_failure(
    provider: &str,
    url: &str,
    error: &crate::app::domain::market_quote::PriceFailure,
) {
    if error.kind != crate::app::domain::market_quote::FailureKind::Unavailable {
        log_provider_request_failure(provider, url, error);
    }
}

/// Removes the client's embedded URL before logging and propagating its error.
pub(super) fn log_reqwest_error_without_url(
    provider: &str,
    url: &str,
    error: reqwest::Error,
) -> reqwest::Error {
    let error = error.without_url();
    log_provider_error_chain(provider, url, &error);
    error
}

/// Removes the client's embedded URI before logging and propagating its error.
pub(super) fn log_rquest_error_without_uri(
    provider: &str,
    url: &str,
    error: rquest::Error,
) -> rquest::Error {
    let error = error.without_uri();
    log_provider_error_chain(provider, url, &error);
    error
}

/// Logs an unsuccessful HTTP response with its endpoint.
pub(super) fn log_unsuccessful_provider_response(provider: &str, url: &str, status: u16) {
    warn!(
        provider,
        endpoint = url_without_query(url),
        status,
        "Provider returned an unsuccessful response"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GIVEN a provider URL with a query and a dynamic path,
    /// WHEN removing its query parameters,
    /// THEN the full path remains and the query is removed.
    #[test]
    fn url_without_query_removes_query_parameters() {
        assert_eq!(
            url_without_query("https://provider.example/chart/ABC?range=1d&key=value"),
            "https://provider.example/chart/ABC"
        );
        assert_eq!(
            url_without_query("https://provider.example/path"),
            "https://provider.example/path"
        );
    }
}
