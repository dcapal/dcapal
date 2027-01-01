# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Passive investors who dollar-cost average into their own portfolios: self-directed,
financially literate, holding a modest number of assets that often track major
indices. They return periodically (weekly, monthly, or quarterly) with new money
and want to know how to split it so the portfolio stays close to their targets.
Between contributions they check what they own, how it has moved, and whether it
has drifted. They may keep several independent portfolios, and clone one to try a
different plan. They place the orders themselves with whichever broker they use.

## Product Purpose

DcaPal is a portfolio management hub: a persistent place where an investor
understands what they own, maintains their holdings and targets, and decides what
to buy or sell to stay on plan. Success means the investor can manage their
portfolio's lifecycle with sound practice and without piecing it together from
spreadsheets and scattered sources.

## Positioning

- Broker-independent and broker-agnostic.
- A consistent, high-quality implementation of common sense and academic evidence
  on personal finance, which is otherwise scattered across many blog posts and
  podcast episodes.
- Integrated tools for the whole portfolio lifecycle, not only a one-off
  allocation calculator.

## Operating Context

- Users revisit on their own investing cadence, on phones and on desktops.
- The Portfolio overview is the entry point. Allocating, rebalancing, and editing
  start from it and return to it.
- A saved portfolio can be used anonymously; an account adds portfolio sync and
  historical views.
- Results are suggestions the user carries out elsewhere.
- Portfolios move in and out as JSON files, and a portfolio summary can be
  downloaded as a PDF.

## Capabilities and Constraints

This describes the target product. Delivery is tracked in
[epic #738](https://github.com/dcapal/dcapal/issues/738), so check the code before
assuming a feature exists.

### Portfolio overview

- Current value, day change, quote currency, and price date.
- Holdings with quantity, price, value, target and current weight, and drift,
  groupable by asset class.
- Drift diagnostics that explain what is outside the drift band and offer a next
  step.
- Model performance history over 1Y, 3Y, 5Y, or Max, available to registered users.

### Holding management

- Search, add, edit, and remove assets, with explicit loading, empty, error, and
  unpriced states.
- Average buy price and a gain estimate.
- Zero, fixed, and variable transaction-fee policies, set per portfolio and
  overridable per asset.

### Portfolio settings

- Name, quote currency, fee defaults, and one portfolio-wide drift band.
- Simple targeting (absolute weight per asset) or Strategic targeting (asset-class
  weights, then relative weights within each class).
- Optional, educational guidance from The Bull v1, previewed and applied only when
  the user asks.

### Allocation tasks

- One Invest entry with two paths: Add money (buy-only) and Rebalance (may suggest
  sales). "Tax Efficient" is only explanatory copy for the buy-only rule, not a
  brand claim.
- Whole or fractional units, full-budget preference, fee impact, and unallocated
  cash.
- The user reviews proposed transactions before updating their holdings.

### Accounts and data

- Multiple portfolios with duplicate (clone) and delete; demo portfolios.
- Anonymous use, with Supabase sign-up and portfolio sync.
- JSON import and export; PDF portfolio summary.
- Market prices from Yahoo Finance and Kraken (including crypto).

### Constraints

- Every screen ships in English and Italian.
- DcaPal does not execute trades or integrate with brokers.
- No transaction ledger and no money-weighted returns; model performance history is
  neither.
- Targets, drift bands, and guidance are never changed or applied automatically.
- Not planned in epic #738: scheduled rebalancing, notifications or alerts, and
  portfolio sharing.
- Domain terminology is defined in [`CONTEXT.md`](CONTEXT.md); use it.

## Brand Commitments

- Name: DcaPal.
- Free for most useful features.
- Keeps adding integrated tools to manage the portfolio lifecycle.
- No financial advice. Guidance is educational and the user decides.
- The founder's personal, first-person voice ("Hey there, I'm Leo!").
- Existing assets: favicons in `images/favicons/`, social card
  `images/dcapal-og-bg-white-focused.jpg`, landing art
  `images/headers/investing_front.svg`. No standalone logo file was found.

## Evidence on Hand

- Demo portfolios at `/demo/60-40`, `/demo/all-seasons`, `/demo/mr-rip`, and
  `/demo/hodlx`.
- Research behind the first allocation framework:
  [`docs/research/the-bull-guidance.md`](../docs/research/the-bull-guidance.md).
  The Bull v1 is the only framework specified so far.
- MIT-licensed public source code.
- No testimonials, usage numbers, press, or case studies exist in the repository.
  Do not invent them.

## Product Principles

1. Turn scattered good practice into one consistent, dependable behaviour.
2. Inform and suggest; the investor decides and executes.
3. Stay neutral toward brokers.
4. Keep most useful features free.
5. Serve the returning investor across the portfolio's life, not a single
   calculation.

## Accessibility & Inclusion

- Mobile first, with one product across phone and desktop widths.
- Keyboard operation, Escape behaviour, clear accessible names, validation
  messages, and status cues that do not rely on color (`AGENTS.md`, #738 story 56).
- No formal WCAG conformance level has been chosen.
