-- Gives every Yahoo listed asset (a Yahoo `assets_data` row whose class is not cash:
-- equities, funds, ETFs) its market in `market_price`, so its price is stored and
-- refreshed by the price worker like a crypto price (see ADR 0008).
--
-- A market is identified by its provider and its id: `UNIQUE (provider, market_id)`
-- replaces `UNIQUE (market_id)`, so a Yahoo `ETH` equity (`eth/usd`, provider Yahoo) and
-- the Kraken `ETH` crypto (`eth/usd`, provider Kraken) coexist. `provider` is the provider
-- of the market's base asset; rows written by an older backend that priced crypto through
-- Yahoo carried the price provider instead, so it is first set to the base asset's.
--
-- A listed asset's market is priced in the major unit of the currency Yahoo lists it in,
-- and its id is the natural one (`vwce.de/eur`). The quote asset is a Yahoo cash row of
-- that currency, created when missing. Prices arrive with the next price worker pass: the
-- new markets are unpriced.
--
-- Existing Kraken and fiat markets are not touched, and neither are their ids.
DO $$
DECLARE
    yf_provider CONSTANT SMALLINT := 2;
    cash_class CONSTANT SMALLINT := 3;
    client_supplied CONSTANT SMALLINT := 0;
    -- Minor currency units Yahoo reports, with the major currency they are a hundredth
    -- of. Mirrors `MINOR_UNITS` in the backend (case matters: GBp is pence, GBP pounds).
    minor_units CONSTANT TEXT[] := ARRAY['GBp', 'GBX', 'ZAc', 'ILA', 'ILa'];
    major_units CONSTANT TEXT[] := ARRAY['GBP', 'GBP', 'ZAR', 'ILS', 'ILS'];
    normalized_count BIGINT;
    zeroed_count BIGINT;
    listed_count BIGINT;
    skipped_count BIGINT;
    quote_asset_count BIGINT;
    market_count BIGINT;
    taken_count BIGINT;
BEGIN
    UPDATE market_price AS p
    SET provider = b.provider
    FROM assets_data AS b
    WHERE b.id = p.base_asset_id AND p.provider <> b.provider;
    GET DIAGNOSTICS normalized_count = ROW_COUNT;

    -- A price or average buy price of 0 is stored as no value, as the v1 synchronization
    -- does since this version (v2 validation rejects a 0). Rows still holding 0, such as
    -- those written by the previous backend or by the rollback of this migration, are
    -- converted so they read as unpriced again.
    UPDATE portfolio_asset
    SET manual_price = NULLIF(manual_price, 0),
        average_buy_price = NULLIF(average_buy_price, 0)
    WHERE manual_price = 0 OR average_buy_price = 0;
    GET DIAGNOSTICS zeroed_count = ROW_COUNT;

    ALTER TABLE market_price DROP CONSTRAINT market_price_market_id_key;
    ALTER TABLE market_price
        ADD CONSTRAINT market_price_provider_market_id_key UNIQUE (provider, market_id);

    CREATE TEMPORARY TABLE listed_asset ON COMMIT DROP AS
    SELECT b.id AS base_id,
           b.symbol,
           UPPER(BTRIM(COALESCE(m.major, b.currency))) AS quote_symbol
    FROM assets_data AS b
    LEFT JOIN UNNEST(minor_units, major_units) AS m(raw, major)
      ON m.raw = BTRIM(b.currency)
    WHERE b.provider = yf_provider
      AND b.asset_class <> cash_class
      AND BTRIM(b.currency) ~ '^[A-Za-z]{3}$'
      AND LENGTH(b.symbol) <= 64
      AND POSITION('/' IN b.symbol) = 0
      AND POSITION('/' IN b.currency) = 0;

    SELECT COUNT(*) INTO listed_count FROM listed_asset;

    -- Listed assets that cannot have a market: a currency that is not a three-letter code
    -- (v1 accepts any text, and a long one exceeds the index limit), a symbol longer than
    -- 64 characters, or a '/' (the separator of market ids) in the symbol or currency.
    SELECT COUNT(*)
    INTO skipped_count
    FROM assets_data AS b
    WHERE b.provider = yf_provider
      AND b.asset_class <> cash_class
      AND NOT EXISTS (SELECT 1 FROM listed_asset AS l WHERE l.base_id = b.id);

    WITH inserted AS (
        INSERT INTO assets_data (id, provider, symbol, name, currency, asset_class, metadata_source)
        SELECT uuidv7(), d.*
        FROM (
            SELECT DISTINCT yf_provider, quote_symbol, quote_symbol, quote_symbol,
                   cash_class, client_supplied
            FROM listed_asset
        ) AS d
        ON CONFLICT (provider, symbol) DO NOTHING
        RETURNING 1
    )
    SELECT COUNT(*) INTO quote_asset_count FROM inserted;

    WITH inserted AS (
        INSERT INTO market_price (market_id, base_asset_id, quote_asset_id, provider)
        SELECT LOWER(l.symbol) || '/' || LOWER(l.quote_symbol),
               l.base_id, q.id, yf_provider
        FROM listed_asset AS l
        JOIN assets_data AS q
          ON q.provider = yf_provider AND q.symbol = l.quote_symbol
        ON CONFLICT DO NOTHING
        RETURNING 1
    )
    SELECT COUNT(*) INTO market_count FROM inserted;

    RAISE NOTICE 'markets whose provider was set to their base asset provider: %',
        normalized_count;
    RAISE NOTICE 'portfolio assets whose price or average buy price of 0 was cleared: %',
        zeroed_count;
    RAISE NOTICE 'Yahoo listed assets found: %', listed_count;
    RAISE NOTICE 'Yahoo listed assets skipped (currency not a three-letter code, symbol over 64 characters, or a "/"): %',
        skipped_count;
    RAISE NOTICE 'Yahoo quote-currency cash assets created: %', quote_asset_count;
    RAISE NOTICE 'listed asset markets created (unpriced): %', market_count;
    -- A listed asset that already has a market (same base and quote) is not skipped; a
    -- market id taken by another base or quote of the same provider is.
    SELECT COUNT(*)
    INTO taken_count
    FROM listed_asset AS l
    JOIN assets_data AS q
      ON q.provider = yf_provider AND q.symbol = l.quote_symbol
    WHERE NOT EXISTS (
        SELECT 1 FROM market_price AS p
        WHERE p.base_asset_id = l.base_id AND p.quote_asset_id = q.id);
    RAISE NOTICE 'listed asset markets skipped (market id taken): %', taken_count;
END
$$;
