use async_trait::async_trait;
use itertools::Itertools;
use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use sqlx::{PgPool, QueryBuilder, query_as};
use uuid::Uuid;

use crate::{
    DateTime,
    app::domain::asset::{AssetRef, ResolvedAsset, StoredAsset},
    ports::outbound::repository::{
        asset::{AssetDirectory, AssetDirectoryError},
        postgres::{
            convert::unnest_refs,
            types::{
                AssetClass as DbAssetClass, MetadataSource as DbMetadataSource,
                Provider as DbProvider,
            },
        },
    },
};

/// PostgreSQL implementation of the shared asset directory.
#[derive(Clone)]
pub struct SqlxAssetDirectory {
    pool: PgPool,
}

impl SqlxAssetDirectory {
    /// Creates an asset directory backed by the provided PostgreSQL pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(sqlx::FromRow)]
struct AssetRow {
    provider: DbProvider,
    symbol: String,
    name: String,
    currency: String,
    asset_class: DbAssetClass,
    metadata_source: DbMetadataSource,
    last_confirm_attempt: Option<jiff_sqlx::Timestamp>,
}

#[async_trait]
impl AssetDirectory for SqlxAssetDirectory {
    async fn find_by_refs(
        &self,
        refs: &[AssetRef],
    ) -> Result<Vec<StoredAsset>, AssetDirectoryError> {
        if refs.is_empty() {
            return Ok(Vec::new());
        }

        let (providers, symbols) = unnest_refs(refs);

        let rows = query_as::<_, AssetRow>(
            "SELECT ad.provider, ad.symbol, ad.name, ad.currency, ad.asset_class,
                    ad.metadata_source, ad.last_confirm_attempt
             FROM assets_data AS ad
             JOIN UNNEST($1::smallint[], $2::text[]) AS wanted(provider, symbol)
               ON ad.provider = wanted.provider AND ad.symbol = wanted.symbol",
        )
        .bind(providers)
        .bind(symbols)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows.into_iter().map(StoredAsset::from).collect())
    }

    async fn upsert_resolved(
        &self,
        assets: &[ResolvedAsset],
    ) -> Result<Vec<AssetRef>, AssetDirectoryError> {
        // One statement cannot touch the same row twice, so keep the first of any duplicates.
        let assets = assets
            .iter()
            .unique_by(|asset| AssetRef::from(*asset))
            .collect::<Vec<_>>();
        if assets.is_empty() {
            return Ok(Vec::new());
        }

        let mut builder = QueryBuilder::new(
            "INSERT INTO assets_data
                 (id, provider, symbol, name, currency, asset_class, metadata_source,
                  created_at, updated_at) ",
        );
        let now = Timestamp::now();
        builder.push_values(assets, |mut row, asset| {
            row.push_bind(Uuid::now_v7())
                .push_bind(DbProvider::from(asset.provider))
                .push_bind(&asset.symbol)
                .push_bind(&asset.name)
                .push_bind(&asset.currency)
                .push_bind(DbAssetClass::from(asset.asset_class))
                .push_bind(DbMetadataSource::ProviderConfirmed)
                .push_bind(now.to_sqlx())
                .push_bind(now.to_sqlx());
        });
        builder.push(
            " ON CONFLICT (provider, symbol) DO UPDATE SET
                  name = EXCLUDED.name,
                  currency = EXCLUDED.currency,
                  asset_class = EXCLUDED.asset_class,
                  metadata_source = EXCLUDED.metadata_source,
                  updated_at = EXCLUDED.updated_at
              WHERE assets_data.metadata_source = ",
        );
        builder.push_bind(DbMetadataSource::ClientSupplied);

        builder.push(" RETURNING provider, symbol");
        let rows = builder
            .build_query_as::<(DbProvider, String)>()
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(provider, symbol)| AssetRef::new(provider.into(), &symbol))
            .collect())
    }

    async fn confirm(&self, refs: &[AssetRef]) -> Result<(), AssetDirectoryError> {
        if refs.is_empty() {
            return Ok(());
        }

        let (providers, symbols) = unnest_refs(refs);

        sqlx::query(
            "UPDATE assets_data AS ad
             SET metadata_source = $3, updated_at = NOW()
             FROM UNNEST($1::smallint[], $2::text[]) AS wanted(provider, symbol)
             WHERE ad.provider = wanted.provider
               AND ad.symbol = wanted.symbol
               AND ad.metadata_source = $4",
        )
        .bind(providers)
        .bind(symbols)
        .bind(DbMetadataSource::ProviderConfirmed)
        .bind(DbMetadataSource::ClientSupplied)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn record_confirm_attempts(
        &self,
        refs: &[AssetRef],
        at: DateTime,
    ) -> Result<(), AssetDirectoryError> {
        if refs.is_empty() {
            return Ok(());
        }

        let (providers, symbols) = unnest_refs(refs);

        sqlx::query(
            "UPDATE assets_data AS ad
             SET last_confirm_attempt = $3
             FROM UNNEST($1::smallint[], $2::text[]) AS wanted(provider, symbol)
             WHERE ad.provider = wanted.provider
               AND ad.symbol = wanted.symbol
               AND ad.metadata_source = $4",
        )
        .bind(providers)
        .bind(symbols)
        .bind(at.to_sqlx())
        .bind(DbMetadataSource::ClientSupplied)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

impl From<AssetRow> for StoredAsset {
    /// Converts a stored row, whose enum columns SQLx has already validated.
    fn from(row: AssetRow) -> Self {
        Self {
            asset: ResolvedAsset {
                provider: row.provider.into(),
                symbol: row.symbol,
                name: row.name,
                currency: row.currency,
                asset_class: row.asset_class.into(),
            },
            source: row.metadata_source.into(),
            last_confirm_attempt: row.last_confirm_attempt.map(jiff_sqlx::Timestamp::to_jiff),
        }
    }
}
