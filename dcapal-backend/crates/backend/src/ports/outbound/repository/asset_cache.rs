//! In-memory cache in front of the shared asset directory.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use moka::sync::Cache;

use crate::{
    DateTime,
    app::domain::asset::{AssetRef, ResolvedAsset, StoredAsset},
    app::infra::stats::{CacheName, observe_cache_lookup},
    ports::outbound::repository::asset::{AssetDirectory, AssetDirectoryError},
};

/// Number of directory entries kept in memory.
pub const ASSET_CACHE_CAPACITY: u64 = 50_000;

/// Safety time-to-live of a cached entry.
///
/// Writes made through this directory refresh their entries, but other writers (another
/// replica, the market discovery that confirms crypto assets, the listed-market setup that
/// creates quote currencies) do not, so an entry is read again after this long.
pub const ASSET_CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// An [`AssetDirectory`] that serves reads from memory and goes to the inner directory
/// only for references it does not hold.
///
/// Entries are keyed by provider and symbol (an [`AssetRef`]), evicted by size and by age.
/// Only stored assets are cached: an asset missing today may be onboarded a moment later,
/// possibly by another replica, and must not read as unknown. Writes go to the inner
/// directory first, then the written entries are read again and replaced, because an
/// upsert is conditional (provider-confirmed rows are never overwritten) and only the
/// database knows what it kept.
pub struct CachedAssetDirectory {
    inner: Arc<dyn AssetDirectory>,
    cache: Cache<AssetRef, StoredAsset>,
}

impl CachedAssetDirectory {
    /// Caches `inner` with the default capacity and time-to-live.
    pub fn new(inner: Arc<dyn AssetDirectory>) -> Self {
        Self::with_limits(inner, ASSET_CACHE_CAPACITY, ASSET_CACHE_TTL)
    }

    /// Caches `inner`, holding at most `capacity` entries for at most `ttl` each.
    pub fn with_limits(inner: Arc<dyn AssetDirectory>, capacity: u64, ttl: Duration) -> Self {
        Self {
            inner,
            cache: Cache::builder()
                .max_capacity(capacity)
                .time_to_live(ttl)
                .build(),
        }
    }

    /// Replaces the cached entries of `refs` with what the inner directory now holds.
    async fn reload_entries(&self, refs: &[AssetRef]) -> Result<(), AssetDirectoryError> {
        if refs.is_empty() {
            return Ok(());
        }
        let fresh = self.inner.find_by_refs(refs).await?;
        for reference in refs {
            self.cache.invalidate(reference);
        }
        for stored in fresh {
            self.cache.insert(AssetRef::from(&stored.asset), stored);
        }
        Ok(())
    }
}

#[async_trait]
impl AssetDirectory for CachedAssetDirectory {
    async fn find_by_refs(
        &self,
        refs: &[AssetRef],
    ) -> Result<Vec<StoredAsset>, AssetDirectoryError> {
        let mut found = Vec::with_capacity(refs.len());
        let mut missing = Vec::new();
        for reference in refs {
            match observe_cache_lookup(CacheName::AssetDirectory, self.cache.get(reference)) {
                Some(stored) => found.push(stored),
                None => missing.push(reference.clone()),
            }
        }
        if missing.is_empty() {
            return Ok(found);
        }

        for stored in self.inner.find_by_refs(&missing).await? {
            self.cache
                .insert(AssetRef::from(&stored.asset), stored.clone());
            found.push(stored);
        }
        Ok(found)
    }

    async fn upsert_resolved(
        &self,
        assets: &[ResolvedAsset],
    ) -> Result<Vec<AssetRef>, AssetDirectoryError> {
        let changed = self.inner.upsert_resolved(assets).await?;
        let refs = assets.iter().map(AssetRef::from).collect::<Vec<_>>();
        self.reload_entries(&refs).await?;
        Ok(changed)
    }

    async fn confirm(&self, refs: &[AssetRef]) -> Result<(), AssetDirectoryError> {
        self.inner.confirm(refs).await?;
        self.reload_entries(refs).await
    }

    async fn record_confirm_attempts(
        &self,
        refs: &[AssetRef],
        at: DateTime,
    ) -> Result<(), AssetDirectoryError> {
        self.inner.record_confirm_attempts(refs, at).await?;
        self.reload_entries(refs).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use jiff::Timestamp;

    use super::*;
    use crate::{
        app::{
            domain::{
                asset::MetadataSource,
                portfolio::{AssetClass, Provider},
            },
            services::asset::AssetService,
        },
        ports::outbound::{adapter::MockAssetProvider, repository::asset::MockAssetDirectory},
    };

    fn reference(symbol: &str) -> AssetRef {
        AssetRef::new(Provider::YF, symbol)
    }

    fn stored(symbol: &str, name: &str, source: MetadataSource) -> StoredAsset {
        StoredAsset {
            asset: ResolvedAsset {
                provider: Provider::YF,
                symbol: symbol.to_string(),
                name: name.to_string(),
                currency: "EUR".to_string(),
                asset_class: AssetClass::Equity,
            },
            source,
            last_confirm_attempt: None,
        }
    }

    /// A directory that holds `rows` and counts its reads.
    fn counting_directory(rows: Vec<StoredAsset>, reads: Arc<AtomicUsize>) -> MockAssetDirectory {
        let mut inner = MockAssetDirectory::new();
        inner.expect_find_by_refs().returning(move |refs| {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok(rows
                .iter()
                .filter(|row| refs.contains(&AssetRef::from(&row.asset)))
                .cloned()
                .collect())
        });
        inner
    }

    /// GIVEN a stored, provider-confirmed asset,
    /// WHEN the same reference is resolved twice through the asset service,
    /// THEN the database is read once: the second resolution is answered from memory and
    /// the provider is never asked.
    #[tokio::test]
    async fn a_second_resolution_of_the_same_reference_reads_no_database() {
        let reads = Arc::new(AtomicUsize::new(0));
        let inner = counting_directory(
            vec![stored("AAPL", "Apple", MetadataSource::ProviderConfirmed)],
            reads.clone(),
        );
        let mut provider = MockAssetProvider::new();
        provider.expect_lookup().never();
        let service = AssetService::new(
            Arc::new(CachedAssetDirectory::new(Arc::new(inner))),
            Arc::new(provider),
        );

        for _ in 0..2 {
            let resolved = service.resolve(&[reference("aapl")]).await.unwrap();
            assert!(resolved.is_clean());
        }

        assert_eq!(reads.load(Ordering::SeqCst), 1);
    }

    /// GIVEN an asset that is not stored yet,
    /// WHEN it is looked up twice,
    /// THEN both lookups read the inner directory: an absent asset is never cached, so one
    /// onboarded meanwhile (possibly by another replica) is found.
    #[tokio::test]
    async fn absent_assets_are_never_cached() {
        let reads = Arc::new(AtomicUsize::new(0));
        let directory =
            CachedAssetDirectory::new(Arc::new(counting_directory(vec![], reads.clone())));

        for _ in 0..2 {
            assert!(
                directory
                    .find_by_refs(&[reference("NEW")])
                    .await
                    .unwrap()
                    .is_empty()
            );
        }

        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }

    /// GIVEN a cached client-supplied asset,
    /// WHEN it is upserted as provider-resolved, then confirmed, then a confirmation attempt is
    /// recorded,
    /// THEN each write replaces the cached entry with what the inner directory holds after it
    /// (one read to refresh), and the following lookups read nothing more.
    #[tokio::test]
    async fn writes_refresh_the_cached_entry() {
        let current = Arc::new(parking_lot::Mutex::new(stored(
            "AAPL",
            "Client name",
            MetadataSource::ClientSupplied,
        )));
        let reads = Arc::new(AtomicUsize::new(0));
        let mut inner = MockAssetDirectory::new();
        {
            let (current, reads) = (current.clone(), reads.clone());
            inner.expect_find_by_refs().returning(move |_| {
                reads.fetch_add(1, Ordering::SeqCst);
                Ok(vec![current.lock().clone()])
            });
        }
        {
            let current = current.clone();
            inner.expect_upsert_resolved().returning(move |_| {
                *current.lock() = stored("AAPL", "Apple Inc.", MetadataSource::ProviderConfirmed);
                Ok(vec![AssetRef::new(Provider::YF, "AAPL")])
            });
        }
        {
            let current = current.clone();
            inner.expect_confirm().returning(move |_| {
                current.lock().source = MetadataSource::ProviderConfirmed;
                Ok(())
            });
        }
        {
            let current = current.clone();
            inner
                .expect_record_confirm_attempts()
                .returning(move |_, at| {
                    current.lock().last_confirm_attempt = Some(at);
                    Ok(())
                });
        }
        let directory = CachedAssetDirectory::new(Arc::new(inner));
        let aapl = [reference("AAPL")];
        assert_eq!(
            directory.find_by_refs(&aapl).await.unwrap()[0].asset.name,
            "Client name"
        );

        directory
            .upsert_resolved(&[
                stored("AAPL", "Apple Inc.", MetadataSource::ProviderConfirmed).asset,
            ])
            .await
            .unwrap();
        let after_upsert = directory.find_by_refs(&aapl).await.unwrap();
        assert_eq!(after_upsert[0].asset.name, "Apple Inc.");
        assert_eq!(after_upsert[0].source, MetadataSource::ProviderConfirmed);

        *current.lock() = stored("AAPL", "Apple Inc.", MetadataSource::ClientSupplied);
        directory.confirm(&aapl).await.unwrap();
        assert_eq!(
            directory.find_by_refs(&aapl).await.unwrap()[0].source,
            MetadataSource::ProviderConfirmed
        );

        let at = Timestamp::from_second(1_700_000_000).unwrap();
        directory.record_confirm_attempts(&aapl, at).await.unwrap();
        assert_eq!(
            directory.find_by_refs(&aapl).await.unwrap()[0].last_confirm_attempt,
            Some(at)
        );
        // One read to load the entry and one to refresh it after each of the three writes.
        assert_eq!(reads.load(Ordering::SeqCst), 4);
    }

    /// GIVEN a cache that holds at most two entries,
    /// WHEN five different assets are looked up,
    /// THEN the cache evicts down to its capacity.
    #[tokio::test]
    async fn the_capacity_bound_evicts_entries() {
        let rows = (0..5)
            .map(|i| stored(&format!("S{i}"), "name", MetadataSource::ProviderConfirmed))
            .collect::<Vec<_>>();
        let refs = rows
            .iter()
            .map(|row| AssetRef::from(&row.asset))
            .collect::<Vec<_>>();
        let directory = CachedAssetDirectory::with_limits(
            Arc::new(counting_directory(rows, Arc::new(AtomicUsize::new(0)))),
            2,
            ASSET_CACHE_TTL,
        );

        assert_eq!(directory.find_by_refs(&refs).await.unwrap().len(), 5);
        directory.cache.run_pending_tasks();

        assert!(directory.cache.entry_count() <= 2);
    }

    /// GIVEN a cached entry and a very short time-to-live,
    /// WHEN the entry outlives it,
    /// THEN the next lookup reads the inner directory again (the safety expiry).
    #[tokio::test]
    async fn entries_expire_after_the_safety_ttl() {
        let reads = Arc::new(AtomicUsize::new(0));
        let directory = CachedAssetDirectory::with_limits(
            Arc::new(counting_directory(
                vec![stored("AAPL", "Apple", MetadataSource::ProviderConfirmed)],
                reads.clone(),
            )),
            10,
            Duration::from_millis(30),
        );
        let aapl = [reference("AAPL")];

        directory.find_by_refs(&aapl).await.unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        directory.find_by_refs(&aapl).await.unwrap();

        assert_eq!(reads.load(Ordering::SeqCst), 2);
    }
}
