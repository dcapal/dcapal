# Context Map

## Contexts

- [DcaPal Frontend](./dcapal-frontend/CONTEXT.md) — lets an investor describe portfolios and generate allocation recommendations.
- [DcaPal Backend](./dcapal-backend/CONTEXT.md) — provides market data, imported portfolio data, and remote storage for saved portfolios.
- [DcaPal Optimizer](./dcapal-optimizer-wasm/CONTEXT.md) — calculates allocation recommendations from portfolio state, target weights, budget, unit rules, and fee policies.

## Relationships

- **Frontend → Backend**: requests asset data, prices, and imported portfolio data; authenticated users can synchronize saved portfolios.
- **Frontend → Optimizer**: sends a versioned, typed input (current holdings with unit rules and fee overrides, budget, buy-only and budget-use settings, drift band and sell eligibility, portfolio fee policy, and either absolute target weights or strategic Asset Class targets with relative weights); receives a typed allocation recommendation (status, structured errors, one row per asset with signed trades, fees, fee impact and reason codes, fee-rejected allocations, and totals including unallocated cash and sale proceeds). The optimizer derives absolute weights from strategic targets. See the [optimizer contract ADR](./dcapal-optimizer-wasm/docs/adr/001-typed-allocation-contract.md).

## Shared language

The contexts share these concepts: `Portfolio`, `shared asset metadata`, `Portfolio Asset relationship`, `Asset Class override`, `quote currency`, `target weight`, `investment budget`, `transaction fee policy`, and `allocation`.
