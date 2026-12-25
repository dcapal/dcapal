//! Port for providers that quote a listed symbol on demand.

use std::time::Duration;

use async_trait::async_trait;

use crate::app::domain::{listed::ListedQuote, market_quote::PriceFailure};

/// A provider that answers the current price of a listed symbol at request time.
///
/// Used only for symbols that are not stored: stored assets are priced by the price
/// worker and read from storage. Implementations ask only their own provider and report
/// every failure; a provider whose own request limiter has no capacity within `max_wait`
/// reports [`PriceFailure::busy`], never a provider error.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait ListedQuoteProvider: Send + Sync {
    /// Fetches the quote of `symbol` exactly as the provider spells it (`GBp` is pence),
    /// waiting at most `max_wait` for capacity.
    async fn fetch_quote(
        &self,
        symbol: &str,
        max_wait: Duration,
    ) -> Result<ListedQuote, PriceFailure>;
}
