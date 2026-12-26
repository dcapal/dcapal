# DcaPal Backend

DcaPal Backend provides market data, temporary portfolio transfer, and remote storage for authenticated users' saved portfolios. It does not execute trades or calculate allocation recommendations.

## Remote storage language

**Application data store**:
The durable PostgreSQL-backed store for DcaPal users, saved portfolios, and
portfolio assets. It is separate from the service that authenticates users.
_Avoid_: Authentication database; Supabase database

**Authentication service**:
The separate Supabase service that issues and validates user sessions. Its
internal data store holds authentication-service data, not DcaPal saved
portfolios, and does not receive DcaPal schema migrations.
_Avoid_: Application data store; application database

## Market data language

**Market asset**:
A provider-confirmed `assets_data` row usable as the base or quote side of a market: Kraken crypto, or a Yahoo cash currency (the eight catalog fiat currencies, and any other currency a Yahoo market is quoted in, which the catalog lists do not show). It is the same shared asset metadata portfolios reference, not a separate catalog.
_Avoid_: Asset, when the distinction from a portfolio asset matters; portfolio asset

**Portfolio asset**:
The Portfolio Asset relationship between a saved Portfolio and shared asset metadata. It owns Portfolio-specific data such as quantity held, manual price, average buy price, fee policy, and an optional Asset Class override. Its target rule is stored in the Portfolio Asset allocation row. It is Portfolio data, not an entry in the market-data catalog, and it may represent an equity even when no market asset exists for it.
_Avoid_: Market asset; holding, when referring to the complete Portfolio entry

**Shared asset metadata**:
The canonical provider-bound record in `assets_data`, identified by numeric provider and upper-case symbol. It owns name and currency metadata plus the shared default Asset Class, with a provenance flag (client-supplied or provider-confirmed); provider-confirmed metadata is never overwritten (see ADR 0005). One record may be linked to many Portfolios.
_Avoid_: Portfolio Asset relationship; current price; display-only asset

**Portfolio Asset relationship**:
The `portfolio_asset` row linking one saved Portfolio to one shared asset metadata record. Its uniqueness is `(portfolio_id, assets_data_id)`, and it never merges holding or allocation values with another Portfolio.
_Avoid_: shared asset metadata; global holding

**Asset Class override**:
An optional class stored on a Portfolio Asset relationship. Null means that the relationship inherits the shared asset metadata default; a non-null value applies only to that Portfolio.
_Avoid_: shared default Asset Class; provider asset type

**Market**:
A priced pair of two market assets: a base asset and a quote asset, stored as one latest-price row keyed by both. Kraken prices crypto markets; Yahoo prices fiat against fiat markets (FX) and the markets of listed assets (see Listed market). A market may have a current market price.
_Avoid_: Portfolio asset; asset, when referring to the pair

**Listed market**:
The market of a listed asset (equity, fund or ETF: a Yahoo asset whose class is not cash), stored in the same table as the catalog markets. Its id is the natural one (`vwce.de/eur`); a market is identified by its provider (that of its base asset) and its id together, so a Yahoo `ETH` quoted in USD and the Kraken `ETH` (both `eth/usd`) never collide, its quote asset is a Yahoo cash row of the asset's currency created on demand, and it exists for every listed asset whose currency is a three-letter code and whose symbol is at most 64 characters (an asset with a malformed or empty currency gets no market and stays unpriced until a v2 lookup corrects it; created at onboarding, by the forward migration for existing assets, and by the price worker for assets stored by other paths). It is created unpriced and gets its first price from the lookup response; the price worker refreshes every listed market, one quote at a time, 200 ms apart by default (`providers.listedRefreshPerSecond`, 5; `0` turns the loop off), so a pass takes about 0.2 seconds per listed market (1,500 in five minutes, 10,000 in about 33 minutes) and stored prices age with the number of listed assets. Listed markets are refreshed by their own loop, independent of the crypto and FX one, listings whose last refresh failed after the healthy ones and each group stalest first; the pass ends after ten consecutive provider errors (errors of listings that already failed stop counting once a listing was priced in the pass) and the loop then waits 15 minutes, and a listing whose last failure was `unavailable` is skipped for 24 hours. When Yahoo quotes a listing in another currency than its market, a client-supplied currency is corrected (the market is replaced) while a provider-confirmed one only records a failure. Catalog readers and hourly reconciliation never see listed markets.
_Avoid_: Portfolio asset; catalog market

**Minor-unit normalization**:
Yahoo quotes some listings in a hundredth of a currency (`GBp` or `GBX` pence, `ZAc` cents, `ILA` or `ILa` agorot, matched case-sensitively). Such prices are stored in the major currency (GBP, ZAR, ILS), divided by 100, and reported that way. Yahoo labelling a pence price `GBP` cannot be detected.
_Avoid_: Currency conversion

**Market price**:
A time-stamped observation of the value of one unit of a market's base asset expressed in its quote asset.
_Avoid_: Conversion rate, when the price belongs to a specific market

**Latest price**:
The most recent market price stored for a market, one row per market, with the provider that supplied it, observation time and storage time. It is replaced in place and is not part of the price series (see ADR 0007).
_Avoid_: Price series; historical price

**Conversion rate**:
The price of one known asset in another known asset, obtained from a direct market or from intermediary markets. When the two assets are the same, the conversion rate is one.
_Avoid_: Market price, when the value is not tied to one specific market; trade price

**Price series**:
An ordered set of daily provider observations for a provider-bound market, with a source timestamp and value for each point.
_Avoid_: Historical chart, when referring to stored market data

**Market data provider**:
An external service that discovers market assets and markets or supplies market prices to DcaPal Backend.
_Avoid_: Portfolio asset provider; broker

## Portfolio storage language

**User**:
An authenticated investor who owns saved portfolios in remote storage.
_Avoid_: Account; customer

**Saved portfolio**:
The server-owned copy of a user's portfolio used for portfolio synchronization. It contains the portfolio definition and its portfolio assets; it is not an order or an executed trade.
_Avoid_: Imported portfolio; account; order

**Portfolio ownership**:
A saved portfolio belongs to one user, and only that user can change or delete it through portfolio synchronization.
_Avoid_: Shared portfolio; global portfolio

**Imported portfolio**:
A temporary portfolio transfer resource created from a valid portfolio definition so a client can fetch it later. It is not owned by an authenticated user and is not a saved portfolio.
_Avoid_: Saved portfolio; portfolio synchronization

**Portfolio synchronization**:
A bidirectional exchange of a user's saved portfolios between the client and backend. A later client version updates the saved portfolio, while a later server version is returned to the client; synchronization also reports saved portfolio deletions and does not execute trades.
_Avoid_: Trade synchronization; portfolio import

**Portfolio import (v2)**:
The creation of a new saved Portfolio from an Imported portfolio. It maps the normalized v1 transfer document to a Simple-mode v2 aggregate with a new identity and saves it through portfolio synchronization, atomically. Assets of unsupported providers are filtered and unheld assets no provider knows are dropped; a duplicate asset, a malformed field, an invalid fee or target, or an unknown held asset rejects the whole import. Every asset, held or not, is priced from stored prices when it can be, with no request to any provider (an asset resolved by this very import is priced by the first price of its lookup): a usable stored price replaces the imported price when it converts into the Portfolio currency (an FX rate exists), otherwise a positive imported price is kept as the manual price. A fiat cash asset (a Yahoo asset whose symbol is a catalog currency, whatever class the document labels it with) always loses the imported price and never needs one: cash is valued at the current FX rate. A held asset with neither rejects the import (502 when its stored refresh failed with a provider error and no imported price exists). The v1 synchronization fills the price of an asset without a manual price (or with a manual price of 0, which counts as none) with its stored price converted into the Portfolio currency (the FX rate itself for fiat cash, 0 when nothing is stored), on the response only; a missing average buy price is always returned as 0 (never a price) and an existing one is kept, and a v1 save of 0 stores no value. An import of more than 50 assets is rejected. The Imported portfolio is not consumed and stays readable until it expires.
_Avoid_: Portfolio synchronization; Imported portfolio, when the saved result is meant

**Portfolio clone**:
A new saved Portfolio that copies the settings, Strategic data, holdings, targets, fee policies, basis costs and manual prices of one of the user's live Portfolios, under a new identity and fresh synchronization metadata. It shares no Portfolio rows with its source and never changes it; provider and last-known prices, derived values, selection and refresh or deletion state are not copied.
_Avoid_: Shared portfolio; Imported portfolio; restore

**Asset reference**:
A provider (`yf` or `kraken`) and an upper-case symbol identifying an asset. The v2 synchronization contract carries assets only as references; the backend resolves their shared metadata from the shared asset directory or the provider, and a Portfolio Asset is identified by its Portfolio and asset reference (see ADR 0005).
_Avoid_: Portfolio Asset ID in the v2 contract; client-supplied asset metadata

**Allocation mode**:
The Portfolio-wide choice between Simple targeting, which uses absolute Portfolio Asset targets, and Strategic targeting, which uses Asset Class targets and relative Portfolio Asset targets.
_Avoid_: Allocation kind; per-asset mode

**Portfolio Asset allocation**:
The target rule owned by one Portfolio Asset relationship. In Simple mode its weight is an absolute Portfolio target; in Strategic mode its weight is relative to the Portfolio Asset's effective Asset Class.
_Avoid_: Holding target, when the target rule is meant

**Strategic Asset Class target**:
The absolute target weight assigned to one Asset Class within a Portfolio in Strategic allocation mode.
_Avoid_: Class weight, when the target is persisted data

**Strategic Portfolio Asset target**:
The relative target weight assigned to one Portfolio Asset within its effective Asset Class in Strategic allocation mode.
_Avoid_: Absolute target, when referring to the Strategic source value

**Portfolio deletion**:
Removal of a saved portfolio from a user's set of portfolios, represented to synchronization clients by a deletion marker.
_Avoid_: Imported portfolio expiry; archive

**Portfolio asset provider**:
The provider identity carried by shared asset metadata. It is different from the market data provider role used by the backend to discover markets and refresh market prices, even when the same external service supplies both.
_Avoid_: Market data provider; broker

**Price quote**:
The current price of one asset reference, in the asset's own currency, with the provider that supplied it, when it was observed and fetched, its source (`provider`, or `lastKnown` when the latest refresh failed) and a status (`usable`, `unavailable`, `providerError`, `malformed`, `pending` or `busy`). A missing, zero, negative or non-finite price is unavailable, never zero (see ADR 0008). A stored asset is read from storage and never fetched at request time: a market never priced is pending. Only a Yahoo symbol that is not stored at all is quoted on demand (see Unstored quote); `busy` means our own Yahoo limiter had no capacity and the client may retry.
_Avoid_: Manual price, which belongs to a Portfolio Asset; historical price

**FX rate**:
The value of one unit of a fiat currency in another, read directly, inverted or triangulated through USD from stored Yahoo markets, reported with its legs and oldest observation. Clients convert values by multiplying a price by the rate.
_Avoid_: Conversion of holdings on the server

**Unstored quote**:
The price of a Yahoo symbol that no Portfolio holds and that is not in `assets_data` (a search result), asked of Yahoo on demand by `/v2/prices`. Nothing is stored for it; the answer, or that Yahoo cannot price the symbol, is kept in memory for 60 seconds under (provider, symbol). It is stored (with its first price) only when a user adds the asset to a Portfolio.
_Avoid_: Stored price; Listed market

**Never stale**:
A stored price is served however old it is, never replaced by an error because it aged. Its observation and fetch times (and a recorded refresh failure, which makes it `lastKnown`) let readers judge it. A long price worker outage is therefore silent to imports except through those fields and the worker failure metrics.
_Avoid_: Expired price; stale-while-revalidate

**Price failure**:
The visible reason a price could not be produced or refreshed: `unavailable`, `providerError`, `malformed` or `busy` (never stored). It is stored next to the last known price and never replaced by another provider's value.
_Avoid_: Silent fallback; provider substitution
