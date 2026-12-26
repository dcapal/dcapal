INSERT INTO users (id, username, email, role)
VALUES
    ('00000000-0000-0000-0000-000000000020', 'listed-user', 'listed@example.com', 'User');

INSERT INTO portfolios (id, user_id, name, currency, created_at, updated_at)
VALUES
    ('10000000-0000-0000-0000-000000000020', '00000000-0000-0000-0000-000000000020', 'Listed', 'EUR', '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z');

-- A Kraken ETH, a Yahoo "ETH" equity, London and Johannesburg listings quoted in minor
-- units, a Yahoo EUR cash asset, a listing with a "/" in its symbol, one with a blank currency, and listings whose currency is
-- not a three-letter code (four letters, a digit, thousands of characters) or whose symbol is
-- longer than 64 characters.
INSERT INTO portfolio_asset (
    id, symbol, portfolio_id, name, asset_class, currency, provider,
    quantity, target_weight, price, average_buy_price, created_at, updated_at
)
VALUES
    ('20000000-0000-0000-0000-000000000020', 'eth', '10000000-0000-0000-0000-000000000020', 'Ethereum', 'CRYPTO', 'USD', 'Kraken', 1, 10, 100, 90, '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z'),
    ('20000000-0000-0000-0000-000000000021', 'ETH', '10000000-0000-0000-0000-000000000020', 'Ethan Allen', 'EQUITY', 'USD', 'YF', 1, 10, 30, 30, '2025-01-01T00:00:01Z', '2025-01-01T00:00:01Z'),
    ('20000000-0000-0000-0000-000000000022', 'vod.l', '10000000-0000-0000-0000-000000000020', 'Vodafone', 'EQUITY', 'GBp', 'YF', 1, 10, 70, 70, '2025-01-01T00:00:02Z', '2025-01-01T00:00:02Z'),
    ('20000000-0000-0000-0000-000000000023', 'npn.jo', '10000000-0000-0000-0000-000000000020', 'Naspers', 'EQUITY', 'ZAc', 'YF', 1, 10, 3000, 3000, '2025-01-01T00:00:03Z', '2025-01-01T00:00:03Z'),
    ('20000000-0000-0000-0000-000000000024', 'eur', '10000000-0000-0000-0000-000000000020', 'Euro', 'CASH', 'EUR', 'YF', 1, 10, 1, 1, '2025-01-01T00:00:04Z', '2025-01-01T00:00:04Z'),
    ('20000000-0000-0000-0000-000000000025', 'a/b', '10000000-0000-0000-0000-000000000020', 'Slash', 'EQUITY', 'EUR', 'YF', 1, 10, 1, 1, '2025-01-01T00:00:05Z', '2025-01-01T00:00:05Z'),
    ('20000000-0000-0000-0000-000000000026', 'nocurrency', '10000000-0000-0000-0000-000000000020', 'No currency', 'EQUITY', ' ', 'YF', 1, 10, 1, 1, '2025-01-01T00:00:06Z', '2025-01-01T00:00:06Z'),
    ('20000000-0000-0000-0000-000000000027', 'fourletters', '10000000-0000-0000-0000-000000000020', 'Four letters', 'EQUITY', 'EURO', 'YF', 1, 10, 1, 1, '2025-01-01T00:00:07Z', '2025-01-01T00:00:07Z'),
    ('20000000-0000-0000-0000-000000000028', 'digit', '10000000-0000-0000-0000-000000000020', 'Digit', 'EQUITY', 'EU1', 'YF', 1, 10, 1, 1, '2025-01-01T00:00:08Z', '2025-01-01T00:00:08Z'),
    ('20000000-0000-0000-0000-000000000029', 'hugecurrency', '10000000-0000-0000-0000-000000000020', 'Huge currency', 'EQUITY', repeat('X', 5000), 'YF', 1, 10, 1, 1, '2025-01-01T00:00:09Z', '2025-01-01T00:00:09Z'),
    ('20000000-0000-0000-0000-00000000002a', repeat('s', 65), '10000000-0000-0000-0000-000000000020', 'Long symbol', 'EQUITY', 'EUR', 'YF', 1, 10, 1, 1, '2025-01-01T00:00:10Z', '2025-01-01T00:00:10Z');
