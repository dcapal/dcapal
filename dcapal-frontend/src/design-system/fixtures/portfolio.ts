export type AssetClass =
  "equities" | "bonds" | "cash" | "crypto" | "commodities" | "other";
export type DriftStatus = "under" | "within" | "over";

export interface PortfolioAsset {
  id: string;
  name: string;
  ticker: string;
  assetClass: AssetClass;
  quantity: number;
  price: number;
  value: number;
  targetWeight: number;
  currentWeight: number;
  driftPp: number;
  /** Deterministic average purchase price used by the presentation stories. */
  averageCostBasis?: number;
  currency?: string;
  /** Human-readable region or denomination used by the presentation layer. */
  region?: string;
}

export interface PortfolioMetric {
  label: string;
  value: string;
  context?: string;
  trend?: "positive" | "negative" | "neutral";
}

export interface ChartPoint {
  period: string;
  total: number;
  equities: number;
  bonds: number;
  cash: number;
  crypto: number;
}

/** The made-up investor whom stories show as signed in. */
export const fixtureUserName = "Alex Morgan";

export const portfolioAssets: PortfolioAsset[] = [
  {
    id: "vwce",
    name: "Vanguard FTSE All-World UCITS ETF",
    ticker: "VWCE",
    assetClass: "equities",
    quantity: 350.66,
    price: 123.84,
    value: 43425.73,
    targetWeight: 30,
    currentWeight: 34.8,
    driftPp: 4.8,
    averageCostBasis: 97.37,
    currency: "EUR",
    region: "Global",
  },
  {
    id: "aggh",
    name: "iShares Core Global Aggregate Bond ETF",
    ticker: "AGGH",
    assetClass: "bonds",
    quantity: 5876.07,
    price: 5.12,
    value: 30085.48,
    targetWeight: 25,
    currentWeight: 24.1,
    driftPp: -0.9,
    averageCostBasis: 4.85,
    currency: "EUR",
    region: "Global",
  },
  {
    id: "ieur",
    name: "iShares MSCI Europe ETF",
    ticker: "IEUR",
    assetClass: "equities",
    quantity: 198.48,
    price: 94.35,
    value: 18726.59,
    targetWeight: 20,
    currentWeight: 15,
    driftPp: -5,
    averageCostBasis: 89.22,
    currency: "EUR",
    region: "Europe",
  },
  {
    id: "vig",
    name: "Vanguard US Dividend Appreciation ETF",
    ticker: "VIG",
    assetClass: "equities",
    quantity: 101.69,
    price: 173.25,
    value: 17617.79,
    targetWeight: 15,
    currentWeight: 14.1,
    driftPp: -0.9,
    averageCostBasis: 165.7,
    currency: "EUR",
    region: "USA",
  },
  {
    id: "cash",
    name: "Cash",
    ticker: "EUR",
    assetClass: "cash",
    quantity: 0,
    price: 1,
    value: 14825.16,
    targetWeight: 10,
    currentWeight: 11.9,
    driftPp: 1.9,
    currency: "EUR",
    region: "EUR",
  },
];

const chartMonths = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
] as const;

/** Stable five-year history used by the presentational chart stories. */
export const chartFixture: ChartPoint[] = Array.from(
  { length: 60 },
  (_, index) => {
    const date = new Date(Date.UTC(2021, 8 + index, 1));
    const equities = 31 + Math.round(index * 0.47);
    const bonds = 19 + Math.round(index * 0.22);
    const cash = 12 + Math.round(index * 0.15);
    const crypto = 10 + Math.round(index * 0.1);

    return {
      period: `${chartMonths[date.getUTCMonth()]} '${String(
        date.getUTCFullYear()
      ).slice(-2)}`,
      total: equities + bonds + cash + crypto,
      equities,
      bonds,
      cash,
      crypto,
    };
  }
);
