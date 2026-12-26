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

-- The previous backend answers 500 for an asset saved without a price and without an
-- average buy price (as v2 stores provider-priced assets), so such rows get the 0 it
-- stores itself. The current backend treats a 0 price as unpriced and prices the row again.
UPDATE portfolio_asset
SET manual_price = 0, average_buy_price = 0
WHERE manual_price IS NULL AND average_buy_price IS NULL;
