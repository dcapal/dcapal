# ADR 0008: v2 market-data contract with provenance and visible failures

- Status: accepted
- Date: 2026-11-22

## Context

The v1 market-data endpoints answer with a bare price or a 404, search is a raw
Yahoo passthrough, and provider failures, stale values and synthetic FX rates are
indistinguishable from "no data". The Portfolio overview and holding flows (#774)
need stable asset identity, the provider and time of every value, and failures that
stay visible. ADR 0007 reserved `market_price.last_error` for this work.

## Decision

- Three JWT-protected endpoints live under `/markets/v2/` next to the asset lookup;
  v1 endpoints are unchanged. Assets are always `{provider: yf|kraken, symbol}`
  references (ADR 0005); wire casing is camelCase, prices and rates are decimal
  strings (ADR 003) and times are RFC 3339.
  - `GET /assets/{provider}/search?query=`: a typed search of one provider, never
    merged across providers. `yf` is a rate-limited (429 when saturated) proxy of
    Yahoo search returning symbol, name, venue and Asset Class derived from
    `quoteType`; Yahoo does not report a currency, so `currency` is null and
    `priceAvailability` is `unknown`. `kraken` searches the Postgres catalog (Kraken
    has no search API); its results are USD-quoted and `priceAvailability` tells
    whether a USD price is stored. The answer carries an `outcome` of `usable`,
    `empty`, `providerError` or `malformed`; provider failures are HTTP 200 with the
    failure in `error`.
  - `GET /prices?asset=<provider>:<symbol>&...` (1 to 20): current prices in the
    asset's own currency, never converted and never fetched from a provider: every
    price is read from storage. Kraken crypto is read from its stored `{symbol}usd`
    market (currency `USD`); a Yahoo symbol is read from the market stored for it, in
    the major unit of the currency Yahoo lists it in (`GBp`, `ZAc` and `ILA` quotes are
    stored as GBP, ZAR and ILS, a hundredth of the quoted number). Each entry
    has provider, `observedAt`, `fetchedAt`, `source`, `status` and `error`.
  - `GET /fx?base=&quote=`: an FX rate between catalog fiat currencies, with the
    provider, the oldest observation among its legs, how it was derived
    (`synthetic`: `none`, `inverse`, `triangulated`) and its legs. Clients cache each
    pair for the `Cache-Control` max-age and convert values themselves
    (price times rate); there is no per-holding FX call.
- Statuses are `usable`, `unavailable`, `providerError`, `malformed`, `pending`
  (a stored market that was never priced) and `busy` (our own Yahoo request limiter had
  no capacity for an on-demand quote; retry shortly, it is not a provider outage and is
  never stored). A missing, zero, negative or non-finite
  price is never a value: it is `unavailable`. The guard lives in application code
  (`validate_price`) and the repository also refuses to store such prices.
- A failed refresh of a stored market is recorded in `last_error` and
  `last_error_at` as `<kind>: <message>` without touching the last known price. The
  next successful price clears it. A price next to a failure is reported `usable`
  with source `lastKnown` and the failure, so stale data is visible rather than
  silent; a fresh price has source `provider`. A manual price is Portfolio data
  (ADR 0003) and is not a market-data source.
- Failures on the wire carry only their kind and a generic message of that kind.
  What the provider or the HTTP client reported is kept in `last_error` and the logs
  and never reaches a client.
- Adapters report typed failures (unavailable, provider error, malformed) and
  never answer with another provider. A Yahoo 200 reply carrying a chart error is a
  provider error, so an error on the 5-minute request no longer falls back to daily
  candles; only "no price" does. Request URLs are percent-encoded. Yahoo and Kraken
  root URLs can be overridden (`yahooBaseUrl`, `krakenBaseUrl` in the provider
  config) so tests run against local HTTP fakes.
- Yahoo listed assets (equities, funds, ETFs: a Yahoo asset whose class is not cash)
  are stored in `market_price` like crypto, one market per asset, under their natural id
  (`vwce.de/eur`). A market is keyed by `(provider, market_id)`, with the provider of its
  base asset, so a Yahoo `ETH` quoted in USD and the Kraken `ETH` (both `eth/usd`) are
  different markets; every read and update names the provider. The quote asset is a Yahoo
  cash row of the asset's currency, created on demand. The first price is stored at
  onboarding from the `meta` block of the lookup response (`regularMarketPrice`,
  `regularMarketTime`); the 5-minute price worker then refreshes every stored listed
  market, `observed_at` being Yahoo's `regularMarketTime` (the fetch time when Yahoo
  gives none) and `fetched_at` the time of the refresh. The worker waits for the shared
  Yahoo limiter (it never rejects) and requests one quote at a time, 200 ms apart by default (five
  requests per second; `providers.listedRefreshPerSecond` changes the rate and `0` does not
  start the loop), and a failed refresh is recorded next to the last
  price. Listed assets are refreshed by their own loop, independent of the crypto and FX
  loop, whose long paced pass must not delay them. Listings are asked about stalest first
  (by the later of the last price and the last failure), so a pass cut short resumes with
  the ones it did not reach; listings whose last refresh failed come after the healthy
  ones, so ones that keep failing cannot delay them. After ten consecutive provider errors (HTTP 429, 403,
  timeouts, 5xx; an `unavailable` or `malformed` answer or a success resets the count) the
  pass stores what it has and ends; once a listing was priced in the pass, a provider error
  of a listing whose last refresh had already failed is not counted (Yahoo is up, that
  listing is the problem), so listings that keep failing cannot make every pass give up; and the loop waits 15 minutes before the next one. A
  listing whose last failure was `unavailable` is skipped for 24 hours. When Yahoo quotes a
  listing in another currency than its market, a client-supplied currency is corrected to
  Yahoo's: the market in the new currency is created, priced with the quote just fetched,
  the old market removed and the cached quote dropped. The correction writes `assets_data`
  directly, so the asset directory cache (10 minutes) bounds how long readers see the old
  currency. A provider-confirmed currency is never changed: the mismatch is logged and
  recorded as a failure. Minor units (`GBp`/`GBX` pence, `ZAc` cents, `ILA`/`ILa` agorot, matched
  case-sensitively) are stored divided by 100 in the major currency; Yahoo is known to
  label some pence quotes `GBP`, which cannot be detected. A listed asset gets a market
  only when its currency is a three-letter code and its symbol is at most 64 characters
  (v1 accepts any text as a currency, and an oversized value breaks the market index): the
  forward migration and the price worker skip the others, which stay unpriced until a v2
  lookup corrects their currency. Reads go cache, then database,
  then Yahoo, and Yahoo is reached only for a symbol that is not stored at all (a search
  result nobody added to a Portfolio): `/prices` asks Yahoo once for it, waiting at most
  ten seconds for the shared limiter, stores nothing for it, and keeps the answer in an
  in-memory cache of unstored symbols (key provider and symbol, 60 s, 10,000 entries) that
  holds a price or, as an absent value, that Yahoo cannot price the symbol; an outage or a
  saturated limiter is not remembered. A stored asset never makes Yahoo requests from a
  read: a market never priced is `pending`, a stored asset without a market is
  `unavailable`, and a stored price is served however old it is (never stale-filtered),
  with its `observedAt` and `fetchedAt` so clients and operators can judge it. Imports
  read stored prices only (the imported price is dropped for a usable provider price only
  when an FX rate converts it into the Portfolio currency, since v1 would otherwise show 0) (an asset the import itself resolved is priced by the first price
  of its lookup), so they make no Yahoo request. A `kraken:` reference only resolves to a market
  priced by Kraken. Stored zero or negative prices read as `unavailable`. Missing or
  invalid bearer tokens are answered 401.
- Fiat cash is not frozen at the FX rate of an export. An import treats a Yahoo asset
  whose symbol is a catalog fiat currency as cash whatever class the document labels it
  with (that label is the user's): it always loses the imported manual price and never
  needs one, so an exported price of 0 still imports. Clients value cash through `/fx`.
- The v1 synchronization (`/v1/sync/portfolios`) requires a price on every asset, while
  provider-priced assets, imported or cloned, have no manual price (and no average buy
  price). Before projecting to v1, `PortfolioService` fills every asset without a manual
  price (a stored 0 counts as none, as an older backend saved it for assets it could not
  price) on a copy of the rows: the manual price becomes the stored provider price
  multiplied by the stored FX rate from the asset's currency to the Portfolio's (1 for the
  same currency); for fiat cash, the FX rate of the currency itself. An existing average
  buy price is a cost basis and is left untouched; a missing one is always returned as 0 by
  v1 (the projection never substitutes the manual price), which clients keep and send back
  and which is stored as no value, and they use the current price for gain calculations,
  so neither a market nor a manual price is ever saved as a cost basis. Only storage is read, with
  one batched price lookup for every returned Portfolio and one FX lookup per distinct
  currency pair, never a provider. An asset with no stored price or no FX rate (a currency
  outside the catalog) gets 0 instead of failing the synchronization with a 500. A v1
  upsert stores a price or average buy price of 0 as no value (NULL), and the forward migration clears the zeros left by an older backend or a rollback (v2 validation rejects a 0), so placeholders are
  never persisted. Known limit: a v1 client that edits such a Portfolio sends the filled
  price back, and it is saved as a manual price.
- `MarketDataService::get_market` reports storage failures as errors instead of
  "market not found". Consequently v1 `/price` answers 500 rather than 404 when the
  database fails.
- `Cache-Control` of `/prices` and `/fx` is private (the endpoints are authenticated) with a max-age up to the end of the
  five-minute validity window of the stalest value, and `no-cache` when any value is
  missing.

## Consequences

- Current prices are separate from the durable daily history of #779.
- The FX rate is derived from the stored USD-pivot markets on each call, with one
  indexed read, and is independent of the v1 conversion cache.
- Listed prices cost one rate-limited upstream call per stored listed market per pass.
  The pass fetches one quote at a time, 200 ms apart by default (five of the 30 requests per second
  of the shared limiter), so user-facing Yahoo proxies, which reject instead of waiting,
  keep about 25 requests per second. A pass takes about N x 0.2 s (1,500 listings in five
  minutes, 10,000 in about 33 minutes) and the next one starts one period after it ends,
  so the age of a stored price grows with the number of listed assets. Results are stored
  every 25 quotes. Each backend replica runs its own pass.
- Cached quotes of listed assets are updated in place by the worker of the same
  process, so a second replica serves a cached quote for up to the 30 second cache
  lifetime before it sees a newer price.
- On-demand quotes of unstored symbols are the only client-driven Yahoo traffic of the
  price reads: up to 20 per `/prices` call (the existing cap), each waiting at most ten
  seconds for the limiter. Concurrent calls for the same unstored symbol may each ask
  Yahoo once before the first answer is cached.
