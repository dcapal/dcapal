use migration::MIGRATOR;
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(
    migrations = false,
    fixtures("pre_shared_schema", "pre_shared_portfolio_assets")
)]
async fn sqlx_migrations_normalize_a_pre_shared_schema(pool: PgPool) -> sqlx::Result<()> {
    // GIVEN a production-shaped pre-shared-asset database,
    // WHEN SQLx applies its migrations, THEN the canonical rows are normalized.
    MIGRATOR.run(&pool).await?;

    let migration_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await?;
    assert_eq!(migration_count, 14);

    let average_buy_price: Option<String> = sqlx::query_scalar(
        "SELECT data_type
         FROM information_schema.columns
         WHERE table_name = 'portfolio_asset'
           AND column_name = 'average_buy_price'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(average_buy_price.as_deref(), Some("numeric"));

    let columns: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT column_name, data_type, is_nullable
         FROM information_schema.columns
         WHERE table_name = 'portfolio_asset'
           AND column_name IN (
               'legacy_provider', 'legacy_asset_class', 'provider', 'asset_class',
               'manual_price', 'price', 'assets_data_id', 'asset_class_override'
           )
         ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        columns,
        vec![
            (
                "asset_class_override".into(),
                "smallint".into(),
                "YES".into()
            ),
            ("assets_data_id".into(), "uuid".into(), "NO".into()),
            ("manual_price".into(), "numeric".into(), "YES".into()),
        ]
    );

    let assets: Vec<(String, i16, i16, Decimal)> = sqlx::query_as(
        "SELECT ad.symbol, ad.provider, ad.asset_class, pa.manual_price
         FROM portfolio_asset AS pa
         JOIN assets_data AS ad ON ad.id = pa.assets_data_id
         ORDER BY ad.symbol",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(assets.len(), 8);
    assert_eq!(
        assets,
        vec![
            ("BTC".into(), 2, 4, Decimal::from(50),),
            ("CASH".into(), 2, 3, Decimal::from(40),),
            ("EQUITY".into(), 2, 1, Decimal::from(110),),
            ("EUR".into(), 2, 3, Decimal::from(30),),
            ("FOO".into(), 1, 2, Decimal::from(20),),
            ("GOLD".into(), 2, 5, Decimal::from(60),),
            ("OTHER".into(), 1, 0, Decimal::from(70),),
            ("TIE".into(), 1, 2, Decimal::from(90),),
        ]
    );

    let foo_asset: (Uuid, String, Decimal) = sqlx::query_as(
        "SELECT pa.id, ad.name, pa.quantity
         FROM portfolio_asset AS pa
         JOIN assets_data AS ad ON ad.id = pa.assets_data_id
         WHERE ad.provider = 1 AND ad.symbol = 'FOO'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(foo_asset.1, "Foo oldest");
    assert_eq!(foo_asset.2, Decimal::from(2));
    assert_eq!(foo_asset.0.get_version_num(), 7);

    let reference_asset_id: Uuid =
        sqlx::query_scalar("SELECT portfolio_asset_id FROM portfolio_asset_reference")
            .fetch_one(&pool)
            .await?;
    assert_eq!(reference_asset_id, foo_asset.0);

    let unchanged_user_id: Uuid = sqlx::query_scalar("SELECT id FROM users")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        unchanged_user_id,
        Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap()
    );
    let unchanged_portfolio_id: Uuid = sqlx::query_scalar("SELECT id FROM portfolios")
        .fetch_one(&pool)
        .await?;
    assert_eq!(
        unchanged_portfolio_id,
        Uuid::parse_str("10000000-0000-0000-0000-000000000001").unwrap()
    );

    let asset_id_position: i32 = sqlx::query_scalar(
        "SELECT ordinal_position::int
         FROM information_schema.columns
         WHERE table_name = 'portfolio_asset' AND column_name = 'id'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(asset_id_position, 1);

    let unique_constraint_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM pg_constraint
             WHERE conrelid = 'portfolio_asset'::regclass
               AND conname = 'portfolio_asset_portfolio_assets_data_key'
         )",
    )
    .fetch_one(&pool)
    .await?;
    assert!(unique_constraint_exists);

    let duplicate_insert = sqlx::query(
        "INSERT INTO portfolio_asset (
             id, portfolio_id, assets_data_id, quantity
         )
         SELECT $1, portfolio_id, assets_data_id, quantity
         FROM portfolio_asset
         WHERE id = $2",
    )
    .bind(Uuid::now_v7())
    .bind(foo_asset.0)
    .execute(&pool)
    .await;
    assert!(duplicate_insert.is_err());

    let ids_before_rerun: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM portfolio_asset ORDER BY id")
            .fetch_all(&pool)
            .await?;

    // GIVEN a successfully applied migration, WHEN SQLx runs it again,
    // THEN it skips the recorded migration and preserves the normalized rows.
    MIGRATOR.run(&pool).await?;
    let rerun_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM portfolio_asset")
        .fetch_one(&pool)
        .await?;
    assert_eq!(rerun_count, 8);

    let ids_after_rerun: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM portfolio_asset ORDER BY id")
            .fetch_all(&pool)
            .await?;
    assert_eq!(ids_after_rerun, ids_before_rerun);

    let check_constraint_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM pg_constraint
         WHERE conrelid = 'portfolio_asset'::regclass
           AND contype = 'c'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(check_constraint_count, 0);

    let uuidv7_relation_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM portfolio_asset
         WHERE SUBSTRING(id::text FROM 15 FOR 1) = '7'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(uuidv7_relation_count, 8);

    let uuidv7_shared_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM assets_data
         WHERE SUBSTRING(id::text FROM 15 FOR 1) = '7'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(uuidv7_shared_count, 8);

    let portfolio_asset_default: Option<String> = sqlx::query_scalar(
        "SELECT column_default
         FROM information_schema.columns
         WHERE table_name = 'portfolio_asset' AND column_name = 'id'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(portfolio_asset_default, None);

    let assets_data_default: Option<String> = sqlx::query_scalar(
        "SELECT column_default
         FROM information_schema.columns
         WHERE table_name = 'assets_data' AND column_name = 'id'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(assets_data_default, None);

    Ok(())
}

#[sqlx::test(migrations = false, fixtures("pre_shared_schema"))]
async fn out_of_range_legacy_targets_do_not_abort_allocation_migration(
    pool: PgPool,
) -> sqlx::Result<()> {
    // GIVEN legacy Portfolio Asset targets include valid and out-of-range
    // values, WHEN SQLx applies the allocation migration, THEN valid values
    // retain their exact decimals and invalid values are left unallocated.
    let user_id = Uuid::parse_str("00000000-0000-0000-0000-000000000002").unwrap();
    let portfolio_id = Uuid::parse_str("10000000-0000-0000-0000-000000000002").unwrap();
    sqlx::query(
        "INSERT INTO users (id, username, email, role)
         VALUES ($1, 'allocation-user', 'allocation-user@example.com', 'User')",
    )
    .bind(user_id)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO portfolios (id, user_id, name, currency)
         VALUES ($1, $2, 'Allocation portfolio', 'EUR')",
    )
    .bind(portfolio_id)
    .bind(user_id)
    .execute(&pool)
    .await?;

    let valid_asset_id = Uuid::parse_str("20000000-0000-0000-0000-000000000020").unwrap();
    let negative_asset_id = Uuid::parse_str("20000000-0000-0000-0000-000000000021").unwrap();
    let excessive_asset_id = Uuid::parse_str("20000000-0000-0000-0000-000000000022").unwrap();
    for (id, symbol, target_weight) in [
        (valid_asset_id, "VALID", "12.3456789012"),
        (negative_asset_id, "NEGATIVE", "-1"),
        (excessive_asset_id, "EXCESSIVE", "100.0000000001"),
    ] {
        let target_weight = target_weight.parse::<Decimal>().unwrap();
        sqlx::query(
            "INSERT INTO portfolio_asset (
                 id, symbol, portfolio_id, name, asset_class, currency, provider,
                 quantity, target_weight, price
             )
             VALUES ($1, $2, $3, $2, 'EQUITY', 'EUR', 'YF', 1, $4, 1)",
        )
        .bind(id)
        .bind(symbol)
        .bind(portfolio_id)
        .bind(target_weight)
        .execute(&pool)
        .await?;
    }

    MIGRATOR.run(&pool).await?;

    let allocations: Vec<(String, Option<Decimal>)> = sqlx::query_as(
        "SELECT ad.symbol, paa.weight
         FROM portfolio_asset AS pa
         JOIN assets_data AS ad ON ad.id = pa.assets_data_id
         LEFT JOIN portfolio_asset_allocation AS paa
           ON paa.portfolio_id = pa.portfolio_id
          AND paa.portfolio_asset_id = pa.id
         WHERE pa.portfolio_id = $1
         ORDER BY ad.symbol",
    )
    .bind(portfolio_id)
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        allocations,
        vec![
            ("EXCESSIVE".into(), None),
            ("NEGATIVE".into(), None),
            ("VALID".into(), Some("12.3456789012".parse().unwrap())),
        ]
    );

    Ok(())
}

#[sqlx::test(
    migrations = false,
    fixtures("pre_shared_schema", "pre_shared_portfolio_assets")
)]
async fn failed_identity_migration_rolls_back_its_changes(pool: PgPool) -> sqlx::Result<()> {
    // GIVEN an unexpected failure while rewriting IDs, WHEN the identity
    // migration runs, THEN its ID and dependent-reference changes roll back.
    sqlx::query(
        "CREATE FUNCTION reject_portfolio_asset_id_rewrite()
         RETURNS trigger AS $$
         BEGIN
             RAISE EXCEPTION 'test identity rewrite failure';
         END;
         $$ LANGUAGE plpgsql;",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "CREATE TRIGGER reject_portfolio_asset_id_rewrite
         BEFORE UPDATE OF id ON portfolio_asset
         FOR EACH ROW EXECUTE FUNCTION reject_portfolio_asset_id_rewrite();",
    )
    .execute(&pool)
    .await?;

    assert!(MIGRATOR.run(&pool).await.is_err());

    let migration_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await?;
    assert_eq!(migration_count, 7);

    let foo_id: Uuid = sqlx::query_scalar(
        "SELECT pa.id
         FROM portfolio_asset AS pa
         JOIN assets_data AS ad ON ad.id = pa.assets_data_id
         WHERE ad.provider = 1 AND ad.symbol = 'FOO'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(
        foo_id,
        Uuid::parse_str("20000000-0000-0000-0000-000000000002").unwrap()
    );
    let reference_id: Uuid =
        sqlx::query_scalar("SELECT portfolio_asset_id FROM portfolio_asset_reference")
            .fetch_one(&pool)
            .await?;
    assert_eq!(reference_id, foo_id);

    let child_migration_applied: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM _sqlx_migrations WHERE version = 20260827000000
         )",
    )
    .fetch_one(&pool)
    .await?;
    assert!(!child_migration_applied);

    Ok(())
}

#[sqlx::test(
    migrations = false,
    fixtures("pre_shared_schema", "legacy_shared_assets")
)]
async fn shared_assets_are_reused_across_portfolios(pool: PgPool) -> sqlx::Result<()> {
    // GIVEN legacy rows for the same provider and symbol in several Portfolios,
    // WHEN the corrective migration runs, THEN it creates one shared asset and
    // keeps one relationship per Portfolio with its own holding values.
    MIGRATOR.run(&pool).await?;

    let shared_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM assets_data")
        .fetch_one(&pool)
        .await?;
    let relationship_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM portfolio_asset")
        .fetch_one(&pool)
        .await?;
    // The listed-asset migration adds the Yahoo EUR cash row quoting the two Yahoo equities.
    assert_eq!(shared_count, 5);
    assert_eq!(relationship_count, 7);

    let canonical: (String, String, i16, i16) = sqlx::query_as(
        "SELECT symbol, name, provider, asset_class
         FROM assets_data
         WHERE provider = 1 AND symbol = 'BTC'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(canonical, ("BTC".into(), "Bitcoin".into(), 1, 4));

    let btc_rows: Vec<(Uuid, Decimal, Option<i16>)> = sqlx::query_as(
        "SELECT pa.id, pa.manual_price, pa.asset_class_override
         FROM portfolio_asset AS pa
         JOIN assets_data AS ad ON ad.id = pa.assets_data_id
         WHERE ad.provider = 1 AND ad.symbol = 'BTC'
         ORDER BY pa.portfolio_id",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(btc_rows.len(), 2);
    assert_eq!(btc_rows[0].1, Decimal::from(100));
    assert_eq!(btc_rows[1].1, Decimal::from(500));
    assert_eq!(btc_rows[0].2, None);
    assert_eq!(btc_rows[1].2, Some(1));
    assert!(
        btc_rows
            .iter()
            .all(|(id, _, _)| id.to_string().as_bytes()[14] == b'7')
    );

    let metadata_conflict_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM portfolio_asset AS pa
         JOIN assets_data AS ad ON ad.id = pa.assets_data_id
         WHERE ad.provider = 1 AND ad.symbol = 'BTC' AND ad.name = 'Bitcoin'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(metadata_conflict_count, 2);

    let provider_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM assets_data WHERE symbol = 'BTC' AND provider = 2",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(provider_count, 0);

    let duplicate_constraint_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)
         FROM pg_constraint
         WHERE conrelid = 'portfolio_asset'::regclass
           AND conname = 'portfolio_asset_portfolio_assets_data_key'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(duplicate_constraint_count, 1);

    Ok(())
}

#[sqlx::test(
    migrations = false,
    fixtures("pre_shared_schema", "legacy_shared_assets")
)]
async fn shared_asset_migration_has_a_development_down_path_and_can_rerun(
    pool: PgPool,
) -> sqlx::Result<()> {
    // GIVEN the corrective migration has run, WHEN development resets only
    // that migration and reapplies it, THEN the relationship data remains
    // recoverable and the migration can be rerun cleanly.
    MIGRATOR.run(&pool).await?;
    MIGRATOR.undo(&pool, 20260814000000).await?;

    let assets_table: Option<String> =
        sqlx::query_scalar("SELECT to_regclass('assets_data')::text")
            .fetch_one(&pool)
            .await?;
    assert_eq!(assets_table, None);

    MIGRATOR.run(&pool).await?;
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT COUNT(*) FROM assets_data),
             (SELECT COUNT(*) FROM portfolio_asset)",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(counts, (5, 7));

    Ok(())
}

#[sqlx::test(
    migrations = false,
    fixtures("pre_shared_schema", "legacy_shared_assets")
)]
async fn portfolios_are_indexed_by_owner_after_migrating(pool: PgPool) -> sqlx::Result<()> {
    // GIVEN a pre-shared schema with legacy Portfolios,
    // WHEN every migration runs,
    // THEN Portfolios can be found by owner through an index, because each
    // synchronization attempt reads all Portfolios of one user.
    MIGRATOR.run(&pool).await?;

    let index: Option<String> = sqlx::query_scalar(
        "SELECT indexname FROM pg_indexes
         WHERE tablename = 'portfolios' AND indexdef LIKE '%(user_id)%'",
    )
    .fetch_optional(&pool)
    .await?;
    assert_eq!(index.as_deref(), Some("idx_portfolios_user_id"));

    Ok(())
}

/// Inserts a shared asset with a fresh UUIDv7 and returns its id.
async fn insert_shared_asset(
    pool: &PgPool,
    provider: i16,
    symbol: &str,
    asset_class: i16,
) -> sqlx::Result<Uuid> {
    sqlx::query_scalar(
        "INSERT INTO assets_data (id, provider, symbol, name, currency, asset_class)
         VALUES (uuidv7(), $1, $2, $2, $2, $3)
         RETURNING id",
    )
    .bind(provider)
    .bind(symbol)
    .bind(asset_class)
    .fetch_one(pool)
    .await
}

/// Links a Portfolio to a shared asset and returns the relationship id.
async fn hold(
    pool: &PgPool,
    portfolio_id: Uuid,
    assets_data_id: Uuid,
    class_override: Option<i16>,
) -> sqlx::Result<Uuid> {
    sqlx::query_scalar(
        "INSERT INTO portfolio_asset (id, portfolio_id, assets_data_id, quantity, asset_class_override)
         VALUES (uuidv7(), $1, $2, 1, $3)
         RETURNING id",
    )
    .bind(portfolio_id)
    .bind(assets_data_id)
    .bind(class_override)
    .fetch_one(pool)
    .await
}

#[sqlx::test(migrations = false, fixtures("pre_shared_schema"))]
async fn kraken_cash_assets_move_to_yahoo_without_merging_holdings(
    pool: PgPool,
) -> sqlx::Result<()> {
    // GIVEN a database at the previous migration holding Kraken cash assets: one without a
    // Yahoo twin, one with a twin of the same class, one whose twin has another class, one
    // whose twin is held by the same Portfolio, one nobody holds, and two outside the fiat
    // catalog (USDT held as cash, DAI held by nobody); plus a Kraken crypto asset,
    const KRAKEN: i16 = 1;
    const YF: i16 = 2;
    const OTHER: i16 = 0;
    const CASH: i16 = 3;
    const CRYPTO: i16 = 4;
    MIGRATOR.run(&pool).await?;
    MIGRATOR.undo(&pool, 20260913000000).await?;

    let user_id = Uuid::parse_str("00000000-0000-0000-0000-000000000003").unwrap();
    let first = Uuid::parse_str("10000000-0000-0000-0000-000000000003").unwrap();
    let second = Uuid::parse_str("10000000-0000-0000-0000-000000000004").unwrap();
    sqlx::query(
        "INSERT INTO users (id, username, email, role)
         VALUES ($1, 'cash-user', 'cash-user@example.com', 'User')",
    )
    .bind(user_id)
    .execute(&pool)
    .await?;
    for portfolio_id in [first, second] {
        sqlx::query(
            "INSERT INTO portfolios (id, user_id, name, currency) VALUES ($1, $2, 'P', 'EUR')",
        )
        .bind(portfolio_id)
        .bind(user_id)
        .execute(&pool)
        .await?;
    }

    let eur = insert_shared_asset(&pool, KRAKEN, "EUR", CASH).await?;
    let usd = insert_shared_asset(&pool, KRAKEN, "USD", CASH).await?;
    let usd_yf = insert_shared_asset(&pool, YF, "USD", CASH).await?;
    let gbp = insert_shared_asset(&pool, KRAKEN, "GBP", CASH).await?;
    let gbp_yf = insert_shared_asset(&pool, YF, "GBP", OTHER).await?;
    let jpy = insert_shared_asset(&pool, KRAKEN, "JPY", CASH).await?;
    let jpy_yf = insert_shared_asset(&pool, YF, "JPY", CASH).await?;
    let _chf = insert_shared_asset(&pool, KRAKEN, "CHF", CASH).await?;
    let _chf_yf = insert_shared_asset(&pool, YF, "CHF", CASH).await?;
    let usdt = insert_shared_asset(&pool, KRAKEN, "USDT", CASH).await?;
    let _dai = insert_shared_asset(&pool, KRAKEN, "DAI", CASH).await?;
    let btc = insert_shared_asset(&pool, KRAKEN, "BTC", CRYPTO).await?;

    let eur_rel = hold(&pool, first, eur, None).await?;
    let usd_rel = hold(&pool, first, usd, None).await?;
    let gbp_rel = hold(&pool, first, gbp, None).await?;
    let usdt_rel = hold(&pool, first, usdt, None).await?;
    let btc_rel = hold(&pool, first, btc, None).await?;
    let jpy_rel = hold(&pool, second, jpy, None).await?;
    let jpy_yf_rel = hold(&pool, second, jpy_yf, None).await?;

    // WHEN the market-data migration runs,
    MIGRATOR.run(&pool).await?;

    // THEN the relationship of every Portfolio ends up on the expected asset,
    async fn target(pool: &PgPool, relationship: Uuid) -> sqlx::Result<(Uuid, Option<i16>)> {
        sqlx::query_as(
            "SELECT assets_data_id, asset_class_override FROM portfolio_asset WHERE id = $1",
        )
        .bind(relationship)
        .fetch_one(pool)
        .await
    }
    // a row without a Yahoo twin is renamed in place, keeping its identity,
    assert_eq!(target(&pool, eur_rel).await?, (eur, None));
    let renamed: i16 = sqlx::query_scalar("SELECT provider FROM assets_data WHERE id = $1")
        .bind(eur)
        .fetch_one(&pool)
        .await?;
    assert_eq!(renamed, YF);
    // a Kraken cash row outside the fiat catalog is not touched,
    assert_eq!(target(&pool, usdt_rel).await?, (usdt, None));
    let usdt_provider: i16 = sqlx::query_scalar("SELECT provider FROM assets_data WHERE id = $1")
        .bind(usdt)
        .fetch_one(&pool)
        .await?;
    assert_eq!(usdt_provider, KRAKEN);
    // relationships are repointed to the existing Yahoo twin,
    assert_eq!(target(&pool, usd_rel).await?, (usd_yf, None));
    // keeping the effective class as an override when the twin's default differs,
    assert_eq!(target(&pool, gbp_rel).await?, (gbp_yf, Some(CASH)));
    // a Portfolio that already holds the twin keeps its relationship on the Kraken row,
    assert_eq!(target(&pool, jpy_rel).await?, (jpy, None));
    assert_eq!(target(&pool, jpy_yf_rel).await?, (jpy_yf, None));
    // other providers' assets are untouched,
    assert_eq!(target(&pool, btc_rel).await?, (btc, None));

    // and only unreferenced Kraken fiat cash rows are deleted: the unreferenced non-fiat
    // cash row (DAI) is kept.
    let remaining: Vec<(i16, String)> = sqlx::query_as(
        "SELECT provider, symbol FROM assets_data
         WHERE provider = $1 AND asset_class IN ($2, $3)
         ORDER BY symbol",
    )
    .bind(KRAKEN)
    .bind(CASH)
    .bind(CRYPTO)
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        remaining,
        vec![
            (KRAKEN, "BTC".to_string()),
            (KRAKEN, "DAI".to_string()),
            (KRAKEN, "JPY".to_string()),
            (KRAKEN, "USDT".to_string()),
        ]
    );
    Ok(())
}

/// GIVEN a database migrated up to the discovery-marker rename, holding a legacy discovery
/// marker, a BTC/EUR market and the formerly colliding pairs AB/CD and A/BCD,
/// WHEN the remaining migrations run,
/// THEN every market keeps its row and gets its lower-case `base/quote` id, and the marker
/// is renamed.
#[sqlx::test(migrations = false)]
async fn market_id_migration_backfills_slash_separated_ids(pool: PgPool) -> sqlx::Result<()> {
    MIGRATOR.run_to(20260914000000, &pool).await?;
    sqlx::query(
        "INSERT INTO assets_data (id, provider, symbol, name, currency, asset_class, metadata_source)
         SELECT uuidv7(), 1, s, s, s, 4, 1 FROM UNNEST(ARRAY['AB','CD','A','BCD','BTC','EUR']) AS s",
    )
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO market_price (base_asset_id, quote_asset_id, provider, fetched_at)
         SELECT b.id, q.id, 1, NOW() - (x.age || ' minutes')::interval
         FROM (VALUES ('AB','CD','10'), ('A','BCD','1'), ('BTC','EUR','5')) AS x(b, q, age)
         JOIN assets_data b ON b.symbol = x.b JOIN assets_data q ON q.symbol = x.q",
    )
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO worker_marker (name, completed_at) VALUES ('cw-last-fetched', NOW())")
        .execute(&pool)
        .await?;

    MIGRATOR.run(&pool).await?;

    let ids: Vec<String> = sqlx::query_scalar("SELECT market_id FROM market_price ORDER BY 1")
        .fetch_all(&pool)
        .await?;
    assert_eq!(ids, ["a/bcd", "ab/cd", "btc/eur"]);
    let markers: Vec<String> = sqlx::query_scalar("SELECT name FROM worker_marker")
        .fetch_all(&pool)
        .await?;
    assert_eq!(markers, ["kraken-discovery-completed"]);
    Ok(())
}

#[sqlx::test(
    migrations = false,
    fixtures("pre_shared_schema", "legacy_listed_assets")
)]
async fn existing_yahoo_listed_assets_get_quote_currencies_and_markets(
    pool: PgPool,
) -> sqlx::Result<()> {
    // GIVEN legacy Portfolios holding a Kraken ETH, a Yahoo "ETH" equity, London and
    // Johannesburg listings quoted in minor units, a Yahoo EUR cash asset, a symbol containing
    // "/", a listing without currency, listings whose currency is not a three-letter code
    // (one of them thousands of characters long) and a symbol longer than 64 characters,
    // WHEN every migration runs,
    // THEN each valid Yahoo listed asset has one unpriced market with its natural id, quoted in
    // the major unit of its currency, the missing quote-currency cash rows exist (and are not
    // duplicated), Yahoo ETH and Kraken ETH coexist, and the invalid listings get none while the migration still succeeds.
    MIGRATOR.run(&pool).await?;

    let markets: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT p.market_id, b.symbol, q.symbol, p.price::text
         FROM market_price AS p
         JOIN assets_data AS b ON b.id = p.base_asset_id
         JOIN assets_data AS q ON q.id = p.quote_asset_id
         ORDER BY p.market_id",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        markets,
        vec![
            ("eth/usd".into(), "ETH".into(), "USD".into(), None),
            ("npn.jo/zar".into(), "NPN.JO".into(), "ZAR".into(), None),
            ("vod.l/gbp".into(), "VOD.L".into(), "GBP".into(), None),
        ]
    );

    let cash: Vec<(String, i16)> = sqlx::query_as(
        "SELECT symbol, metadata_source FROM assets_data
         WHERE provider = 2 AND asset_class = 3 ORDER BY symbol",
    )
    .fetch_all(&pool)
    .await?;
    // The EUR row of the legacy Portfolio is kept as it was; the others are created.
    assert_eq!(
        cash,
        vec![
            ("EUR".to_string(), 0),
            ("GBP".to_string(), 0),
            ("USD".to_string(), 0),
            ("ZAR".to_string(), 0)
        ]
    );

    let kraken_eth: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM assets_data WHERE provider = 1 AND symbol = 'ETH'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(kraken_eth, 1);

    // GIVEN the migration already ran, WHEN its backfill statement logic is replayed by the
    // price worker's ensure step, THEN nothing changes.
    let ensured =
        dcapal_backend::ports::outbound::repository::market_data::MarketDataRepository::new(
            pool.clone(),
        )
        .ensure_listed_markets()
        .await
        .unwrap();
    assert_eq!(ensured, Default::default());

    Ok(())
}

/// GIVEN a database migrated up to the market id column, holding a Kraken `ETH/USD` crypto
/// market that an older backend stored under Yahoo's code (Yahoo priced it), a Yahoo FX market,
/// and a Yahoo "ETH" equity quoted in USD,
/// WHEN the remaining migrations run,
/// THEN the key is `(provider, market_id)` instead of the market id alone, the crypto market
/// is back under its base asset's provider (Kraken), the equity gets the natural market id
/// `eth/usd` under Yahoo next to it, and a second market with an already taken
/// `(provider, market_id)` is refused.
#[sqlx::test(migrations = false)]
async fn markets_are_keyed_by_provider_and_id_so_two_eth_markets_coexist(
    pool: PgPool,
) -> sqlx::Result<()> {
    MIGRATOR.run_to(20260923000000, &pool).await?;
    sqlx::query(
        "INSERT INTO assets_data (id, provider, symbol, name, currency, asset_class, metadata_source)
         VALUES (uuidv7(), 1, 'ETH', 'ETH', 'ETH', 4, 1),
                (uuidv7(), 2, 'ETH', 'Ethan Allen', 'USD', 1, 1),
                (uuidv7(), 2, 'USD', 'USD', 'USD', 3, 1),
                (uuidv7(), 2, 'EUR', 'EUR', 'EUR', 3, 1)",
    )
    .execute(&pool)
    .await?;
    // The crypto market carries Yahoo's code, as when Yahoo priced crypto.
    sqlx::query(
        "INSERT INTO market_price (market_id, base_asset_id, quote_asset_id, provider)
         SELECT x.id, b.id, q.id, 2
         FROM (VALUES ('eth/usd', 1, 'ETH', 'USD'), ('eur/usd', 2, 'EUR', 'USD'))
              AS x(id, bp, bs, qs)
         JOIN assets_data b ON b.provider = x.bp AND b.symbol = x.bs
         JOIN assets_data q ON q.provider = 2 AND q.symbol = x.qs",
    )
    .execute(&pool)
    .await?;

    MIGRATOR.run(&pool).await?;

    let markets: Vec<(i16, String, String)> = sqlx::query_as(
        "SELECT p.provider, p.market_id, b.symbol
         FROM market_price AS p JOIN assets_data AS b ON b.id = p.base_asset_id
         ORDER BY p.provider, p.market_id, b.symbol",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        markets,
        vec![
            (1, "eth/usd".to_string(), "ETH".to_string()),
            (2, "eth/usd".to_string(), "ETH".to_string()),
            (2, "eur/usd".to_string(), "EUR".to_string()),
        ]
    );
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT conname FROM pg_constraint
         WHERE conrelid = 'market_price'::regclass AND contype = 'u'",
    )
    .fetch_all(&pool)
    .await?;
    assert_eq!(keys, ["market_price_provider_market_id_key"]);

    // The same provider cannot have two markets under one id.
    let duplicate = sqlx::query(
        "INSERT INTO market_price (market_id, base_asset_id, quote_asset_id, provider)
         SELECT 'eth/usd', b.id, q.id, 2
         FROM assets_data b, assets_data q
         WHERE b.provider = 2 AND b.symbol = 'EUR' AND q.provider = 2 AND q.symbol = 'EUR'",
    )
    .execute(&pool)
    .await;
    assert!(duplicate.is_err());
    Ok(())
}

/// GIVEN a Portfolio holding an asset saved without any price (as v2 stores provider-priced
/// assets) and one with a manual price, on a fully migrated database,
/// WHEN the listed-asset migration is rolled back,
/// THEN the price-less row gets the price and average buy price 0 that the previous backend
/// can read, and the row with a manual price is left alone; and WHEN the migration is applied
/// again (a redeploy), THEN the zeros become no value again, which v2 validation accepts, and
/// the row with a manual price still keeps it.
#[sqlx::test(migrations = false)]
async fn rolling_back_the_listed_asset_migration_gives_price_less_assets_a_zero_price(
    pool: PgPool,
) -> sqlx::Result<()> {
    MIGRATOR.run(&pool).await?;
    let user_id = Uuid::parse_str("00000000-0000-0000-0000-000000000030").unwrap();
    let portfolio_id = Uuid::parse_str("10000000-0000-0000-0000-000000000030").unwrap();
    sqlx::query(
        "INSERT INTO users (id, username, email, role)
         VALUES ($1, 'rollback-user', 'rollback@example.com', 'User')",
    )
    .bind(user_id)
    .execute(&pool)
    .await?;
    sqlx::query("INSERT INTO portfolios (id, user_id, name, currency) VALUES ($1, $2, 'P', 'EUR')")
        .bind(portfolio_id)
        .bind(user_id)
        .execute(&pool)
        .await?;
    let priceless = insert_shared_asset(&pool, 1, "BTC", 4).await?;
    let priced = insert_shared_asset(&pool, 1, "ETH", 4).await?;
    let priceless_row = hold(&pool, portfolio_id, priceless, None).await?;
    let priced_row = hold(&pool, portfolio_id, priced, None).await?;
    sqlx::query("UPDATE portfolio_asset SET manual_price = 7 WHERE id = $1")
        .bind(priced_row)
        .execute(&pool)
        .await?;

    MIGRATOR.undo(&pool, 20260923000000).await?;

    let prices: Vec<(Uuid, Option<Decimal>, Option<Decimal>)> = sqlx::query_as(
        "SELECT id, manual_price, average_buy_price FROM portfolio_asset WHERE id = ANY($1)",
    )
    .bind(vec![priceless_row, priced_row])
    .fetch_all(&pool)
    .await?;
    let price_of = |id: Uuid| {
        prices
            .iter()
            .find(|row| row.0 == id)
            .map(|row| (row.1, row.2))
    };
    assert_eq!(
        price_of(priceless_row),
        Some((Some(Decimal::ZERO), Some(Decimal::ZERO)))
    );
    assert_eq!(price_of(priced_row), Some((Some(Decimal::from(7)), None)));

    MIGRATOR.run(&pool).await?;

    let again: Vec<(Uuid, Option<Decimal>, Option<Decimal>)> = sqlx::query_as(
        "SELECT id, manual_price, average_buy_price FROM portfolio_asset WHERE id = ANY($1)",
    )
    .bind(vec![priceless_row, priced_row])
    .fetch_all(&pool)
    .await?;
    let after = |id: Uuid| {
        again
            .iter()
            .find(|row| row.0 == id)
            .map(|row| (row.1, row.2))
    };
    assert_eq!(after(priceless_row), Some((None, None)));
    assert_eq!(after(priced_row), Some((Some(Decimal::from(7)), None)));
    Ok(())
}
