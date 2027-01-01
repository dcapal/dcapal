import type { Meta, StoryObj } from "@storybook/react-webpack5";
import { PortfolioValueHistory } from "../../components/patterns/portfolio-value-history";

const meta = {
  title: "Patterns / Portfolio value history",
  component: PortfolioValueHistory,
  args: {
    currency: "EUR",
    caption: "Sample history for this demo portfolio.",
  },
  parameters: { layout: "padded" },
} satisfies Meta<typeof PortfolioValueHistory>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Explains the empty state when no recorded observations can be plotted. */
export const NoRecordedValues: Story = {
  args: { observations: [] },
};

/** Shows one dated value until the investor selects a range with more history. */
export const SparseHistory: Story = {
  args: {
    observations: [
      { timestamp: Date.UTC(2026, 7, 2), value: 11_000_000_000 },
      { timestamp: Date.UTC(2026, 0, 2), value: 11_000_000_500 },
      { timestamp: Date.UTC(2026, 8, 2), value: Number.NaN },
      { timestamp: Date.UTC(2026, 7, 2), value: 11_000_001_000 },
    ],
  },
};
