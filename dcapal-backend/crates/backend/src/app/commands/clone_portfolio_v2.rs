//! The command that copies a saved v2 Portfolio into an independent new one.

use jiff::Timestamp;
use uuid::Uuid;

use super::sync_portfolios_v2::{
    SyncPortfoliosV2Command, SyncPortfoliosV2CommandError, validation::SCHEMA_VERSION,
};
use crate::{
    app::{
        domain::portfolio::{PortfolioV2, SyncPortfoliosV2Request},
        services::asset::AssetService,
    },
    ports::outbound::repository::portfolio::{PortfolioRepository, PortfolioRepositoryError},
};

/// A validated request to save a copy of one of the user's Portfolios.
///
/// The copy carries the source's settings, Strategic data, holdings, targets,
/// fee policies, basis costs and manual prices under a new identity and a fresh
/// `last_updated_at`. Nothing derived from provider prices is copied, because
/// the stored aggregate holds none.
#[derive(Debug, Clone, PartialEq)]
pub struct ClonePortfolioV2Command {
    portfolio_id: Uuid,
    sync: SyncPortfoliosV2Command,
}

impl ClonePortfolioV2Command {
    /// Reads the user's Portfolio `source_id` and builds the aggregate to save
    /// as `portfolio_id`, stamped with `now`. Performs reads only.
    ///
    /// A Portfolio that does not exist or is deleted is
    /// [`ClonePortfolioV2CommandError::NotFound`]; one owned by another user is
    /// [`ClonePortfolioV2CommandError::Ownership`].
    pub async fn try_new(
        user_id: Uuid,
        source_id: Uuid,
        portfolio_id: Uuid,
        now: Timestamp,
        portfolios: &dyn PortfolioRepository,
        assets: &AssetService,
    ) -> Result<Self, ClonePortfolioV2CommandError> {
        let owned = portfolios
            .load_portfolio(source_id)
            .await
            .map_err(ClonePortfolioV2CommandError::Repository)?
            .ok_or(ClonePortfolioV2CommandError::NotFound)?;
        if owned.owner != user_id {
            return Err(ClonePortfolioV2CommandError::Ownership);
        }
        // A tombstone has no content, so it is as absent as an unknown Portfolio.
        let source = owned
            .portfolio
            .to_portfolio()
            .ok_or(ClonePortfolioV2CommandError::NotFound)?;

        let request = SyncPortfoliosV2Request {
            schema_version: SCHEMA_VERSION,
            portfolios: vec![PortfolioV2 {
                id: portfolio_id,
                last_updated_at: now,
                ..source
            }],
            deleted_portfolios: Vec::new(),
        };
        let sync = SyncPortfoliosV2Command::try_new(user_id, request, portfolios, assets).await?;
        Ok(Self { portfolio_id, sync })
    }

    /// Returns the identity the copy is saved under.
    pub const fn portfolio_id(&self) -> Uuid {
        self.portfolio_id
    }

    /// Consumes the command and returns the synchronization that saves it.
    pub fn into_sync(self) -> SyncPortfoliosV2Command {
        self.sync
    }
}

/// Failure while building a [`ClonePortfolioV2Command`].
#[derive(Debug, thiserror::Error)]
pub enum ClonePortfolioV2CommandError {
    /// The source Portfolio does not exist or has been deleted.
    #[error("the Portfolio to clone does not exist")]
    NotFound,
    /// The source Portfolio belongs to another user.
    #[error("the Portfolio to clone is owned by another user")]
    Ownership,
    /// The source Portfolio could not be read.
    #[error("could not read the Portfolio to clone")]
    Repository(#[source] PortfolioRepositoryError),
    /// The copy failed v2 synchronization checks.
    #[error("the cloned Portfolio cannot be synchronized")]
    Sync(#[from] SyncPortfoliosV2CommandError),
}
