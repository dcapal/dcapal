-- Removes the markets of Yahoo listed assets, then restores the key on the market id alone.
-- The Yahoo cash rows created for their quote currencies are kept: portfolios may
-- reference them.
DELETE FROM market_price AS p
USING assets_data AS b
WHERE b.id = p.base_asset_id
  AND b.provider = 2
  AND b.asset_class <> 3;

ALTER TABLE market_price DROP CONSTRAINT IF EXISTS market_price_provider_market_id_key;
ALTER TABLE market_price ADD CONSTRAINT market_price_market_id_key UNIQUE (market_id);
