---
name: DcaPal
description: A calm instrument for reading and steering a portfolio across its life.
colors:
  rust: "oklch(48% 0.16 37)"
  rust-hover: "oklch(43% 0.17 37)"
  rust-pressed: "oklch(38% 0.16 37)"
  rust-wash: "oklch(95% 0.03 60)"
  on-rust: "oklch(99% 0.003 85)"
  ivory-canvas: "oklch(98% 0.012 88)"
  paper: "oklch(99.8% 0.004 88)"
  paper-subtle: "oklch(97% 0.014 88)"
  paper-emphasis: "oklch(94.5% 0.026 83)"
  deep-ink: "oklch(25% 0.035 255)"
  ink-muted: "oklch(45% 0.025 255)"
  ink-subtle: "oklch(52% 0.02 255)"
  rule: "oklch(88.5% 0.013 83)"
  rule-strong: "oklch(64% 0.018 250)"
  night-chrome: "oklch(22% 0.03 255)"
  success: "oklch(48% 0.13 158)"
  success-wash: "oklch(95% 0.035 158)"
  warning: "oklch(47% 0.12 65)"
  warning-wash: "oklch(96% 0.04 87)"
  destructive: "oklch(50% 0.18 25)"
  destructive-wash: "oklch(96% 0.03 25)"
  info: "oklch(48% 0.12 245)"
  info-wash: "oklch(95% 0.03 245)"
  asset-equities: "oklch(61% 0.12 300)"
  asset-bonds: "oklch(70% 0.11 76)"
  asset-cash: "oklch(58% 0.11 158)"
  asset-crypto: "oklch(59% 0.16 44)"
  asset-commodities: "oklch(65% 0.14 55)"
  asset-other: "oklch(62% 0.025 255)"
typography:
  headline:
    fontFamily: "Instrument Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "2rem"
    fontWeight: 650
    lineHeight: 1.2
  title:
    fontFamily: "Instrument Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "1.125rem"
    fontWeight: 600
    lineHeight: 1.2
  body:
    fontFamily: "Instrument Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "1rem"
    fontWeight: 400
    lineHeight: 1.5
  control:
    fontFamily: "Instrument Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "0.875rem"
    fontWeight: 500
    lineHeight: 1.25
  label:
    fontFamily: "Instrument Sans, ui-sans-serif, system-ui, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 600
    lineHeight: 1
rounded:
  sm: "0.25rem"
  md: "0.375rem"
  lg: "0.5rem"
  pill: "999px"
spacing:
  "1": "0.25rem"
  "2": "0.375rem"
  "3": "0.625rem"
  "4": "0.875rem"
  "5": "1rem"
  "6": "1.25rem"
  "8": "1.5rem"
  "10": "2rem"
  "12": "2.5rem"
  "16": "3rem"
components:
  button-primary:
    backgroundColor: "{colors.rust}"
    textColor: "{colors.on-rust}"
    typography: "{typography.control}"
    rounded: "{rounded.md}"
    padding: "0.375rem 0.875rem"
    height: "2.5rem"
  button-primary-hover:
    backgroundColor: "{colors.rust-hover}"
  button-secondary:
    backgroundColor: "{colors.paper-emphasis}"
    textColor: "{colors.deep-ink}"
    rounded: "{rounded.md}"
    height: "2.5rem"
  button-outline:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.deep-ink}"
    rounded: "{rounded.md}"
    height: "2.5rem"
  input:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.deep-ink}"
    rounded: "{rounded.md}"
    padding: "0.375rem 0.625rem"
    height: "2.5rem"
  card:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.deep-ink}"
    rounded: "{rounded.lg}"
    padding: "1rem"
  badge-neutral:
    backgroundColor: "{colors.paper-emphasis}"
    textColor: "{colors.deep-ink}"
    typography: "{typography.label}"
    rounded: "{rounded.pill}"
    padding: "0.25rem 0.375rem"
  badge-warning:
    backgroundColor: "{colors.warning-wash}"
    textColor: "{colors.warning}"
    rounded: "{rounded.pill}"
---

# Design System: DcaPal

## Overview

**Creative North Star: "The Calm Instrument"**

DcaPal is an instrument an investor consults to learn the condition of a
portfolio, and then acts on. It reads precisely and without drama. The first
reading is what the portfolio is worth now, the second is how it got there, and
the third is whether it still matches the plan. Drift is one of those readings.
Each tool added over the portfolio's life is another face of the same
instrument, so no single feature owns the layout for good.

Warm paper, deep ink text, thin rules, and small radii define the workspace.
The warm top bar sits above a quieter navigation row and a paper work area.
Aligned figures and a clear reading order make the figures easy to scan. This is the system in `src/design-system/` and its
Storybook. The older Tailwind screens are legacy and are not a reference.

It must never look like a trading terminal, a crypto hype page, a generic SaaS
dashboard, or a bank portal.

**Key Characteristics:**

- Value first, history second, plan third.
- One rust action among calm neutrals.
- Figures in tabular numerals.
- Compact cards with thin borders and restrained elevation.
- The same information on phone and desktop.

### Named Rules

**The Reading Order Rule.** A portfolio screen answers "what is it worth?", then
"how has it moved?", then "is it on plan?", in that order of emphasis.

**The Many Faces Rule.** A single analysis, drift included, is a panel or a view
within the portfolio, never the frame that everything else hangs from.

## Colors

Warm paper and blue-black ink carry the screen; rust marks what you can do.

### Primary

- **Rust** (`rust`): primary actions, selection, active tabs, links and the focus
  ring. `rust-wash` backs highlighted menu items and primary badges.

### Neutral

- **Ivory Canvas** (`ivory-canvas`): the broader application canvas.
- **Paper** (`paper`): the portfolio work area and footer, cards, inputs,
  popups and tables.
- **Paper Subtle** (`paper-subtle`): portfolio navigation, class comparisons
  and group rows.
- **Paper Emphasis** (`paper-emphasis`): the portfolio top bar, total rows,
  secondary buttons and neutral badges.
- **Deep Ink** (`deep-ink`): text. `ink-muted` is supporting text, `ink-subtle`
  is placeholders.
- **Rules** (`rule`, `rule-strong`): dividers and card borders; the strong one
  outlines inputs and outline buttons.
- **Night Chrome** (`night-chrome`): an opt-in dark shell, such as the dark
  footer. Never the default.

### Status

- **Success, Warning, Destructive, Info**: solid text on the matching wash.

### Asset classes

Equities, Bonds, Cash, Crypto, Commodities and Other each have one fixed color
(`asset-*`), used for class edges, dots and chart series.

### Named Rules

**The Rust Means Action Rule.** Rust is for acting and selecting. It is not
decoration and it is not a data series.

**The Never Colour Alone Rule.** Every status pairs colour with a sign, a word or
an icon, plus screen-reader text.

## Typography

**Font:** Instrument Sans (with `ui-sans-serif`, `system-ui` fallbacks), used for
everything, self-hosted. A monospace stack is defined for technical strings only.

### Hierarchy

- **Headline** (650, up to 2rem, 1.2): result titles; page headers scale from
  1.5rem to 2rem.
- **Title** (600, 1.125rem, 1.2): card and section titles. Dialog titles are
  1.5rem at 650.
- **Body** (400, 1rem, 1.5).
- **Control** (500, 0.875rem): buttons, field labels, menu items.
- **Label** (600, 0.75rem): table headers and badges. Descriptions and hints use
  0.75rem to 0.875rem in `ink-muted`.

Metric values are 650 with tabular numerals and scale with their card.

### Named Rules

**The Whole Figure Rule.** Numbers use tabular numerals, and a value never wraps
inside a figure.

## Layout

Pages are at most 78rem wide (settings 56rem, forms 32rem) with a fluid gutter of
`clamp(1rem, 3vw, 2rem)` and a 3.5rem top bar.

Phone is up to `47.99rem`, desktop from `48rem`, with no other viewport split.
Holdings are cards below it and a table from it, with only the one in view
mounted. Dialogs become full-height drawers on phones. Invest patterns adapt to
their container width. The Overview starts with a ruled value summary and
value history. A compact class comparison precedes the holdings table in
Strategic allocation. The Settings form uses ruled sections with a description
beside each control group at wider widths.

## Elevation & Depth

Depth is mostly paper on canvas, separated by a 1px rule.

### Shadow Vocabulary

- **Raised** (`0 1px 2px oklch(25% 0.035 255 / 0.04), 0 3px 8px oklch(25% 0.035 255 / 0.03)`):
  cards and the switch thumb.
- **Overlay** (`0 14px 36px oklch(25% 0.035 255 / 0.16), 0 4px 10px oklch(25% 0.035 255 / 0.06)`):
  dialogs, drawers, menus, tooltips and the floating action button.
- **Sticky edge** (`-8px 0 8px -8px oklch(25% 0.035 255 / 0.2)`): the pinned
  table column while content is hidden beside it.

### Named Rules

**The Quiet Lift Rule.** A strong shadow means the thing floats above the page.
Resting content never uses it.

## Shapes

Radii are small: 0.25rem for menu items and checkboxes, 0.375rem for controls,
0.5rem for cards, tables and popups. Pills are for badges, floating actions and
the class-weight bar. Icon buttons, radios and the floating button are
circular. Borders are 1px, with a 2px rule under active tabs. Small colored
dots identify asset classes in mobile holdings and transaction lists.

## Components

Precise and quiet: thin borders, small radii, short transitions (120ms). With
reduced motion requested, skeletons stop pulsing and the switch thumb and
disclosure chevrons change position at once; colour transitions stay.

### Buttons

2.5rem tall (2rem small, 3rem large), 0.375rem radius, 500 weight.

- **Primary:** rust, with darker hover and pressed steps. One per view.
- **Secondary, Outline, Ghost:** emphasis paper; bordered paper; transparent.
- **Destructive:** solid destructive. **Link:** underlined rust text.
- **Focus:** 2px rust outline, 2px offset. **Disabled:** 55% opacity.

### Segmented controls

The selected option takes a rust wash and an inset rust bar, so selection does
not rest on colour alone.

### Badges

Pills with 0.75rem semibold text: neutral, primary, success, warning and
destructive, each a wash with solid text.

### Cards

Paper, 1px rule, 0.5rem radius, raised shadow, 1rem padding (0.875rem compact).
The ghost variant sits flat on the canvas for onboarding.

### Inputs and Fields

2.5rem tall, strong rule, paper background. Units such as `%` or `EUR` sit inside
the control. Invalid fields get a destructive border and a small error message.
On phones, inputs, textareas and select triggers use 1rem text so that focusing
them does not zoom the page, and every button and select is at least 2.75rem.

### Navigation

The warm top bar holds the portfolio switcher and account controls. On
desktop, a horizontal portfolio navigation row shares the content gutter and
underlines the current page in rust. On phones the same links appear in the
navigation drawer. Page actions sit in the header on desktop and behind one
floating button on phones. A slim workspace footer holds Help centre, Privacy
policy and Terms of service.

### Holdings collection

The single way to list holdings: grouped table on desktop, cards with
class-colored dots on phones, with the same labels and actions. Card icon
buttons grow to 2.75rem on phones.

### Drift reading

A bordered wash with an icon, a semibold statement and a muted detail: warning
when above target, info when below, success within the band. Drift is also shown
as a signed badge (`+6.2 pp`) with an up, down or check icon, and its status in
the tooltip and screen-reader text: warning when over, rust wash when under, success when on target. One
Portfolio-wide drift band judges every asset and class. A gauge that places the current weight against
target and band is an approved idea for drift views and is not built yet.

### Charts

The Overview value history uses one ink line, subdued grid lines and compact
currency labels. The 1M, 3M, 6M and 12M options sit next to the chart heading.
Demo stories use labeled sample data for the selected portfolio.

The standalone asset-class history uses a single baseline, muted 0.75rem axis
labels, series in asset class colors with a visible legend, and a shorter plot
on phones. A segmented control sets the range. The tooltip shows a swatch,
class, and amount per row, followed by the total, in ink on a surface card.
It stays at the top of the plot and closes with Escape.

## Do's and Don'ts

### Do:

- **Do** lead with current value, then performance, then balance against plan.
- **Do** use the `--dcapal-*` tokens and an existing primitive or pattern first.
- **Do** keep one primary rust action per view.
- **Do** pair every status colour with a sign, word or icon.
- **Do** give phone and desktop the same information, labels and actions.
- **Do** use tabular numerals for figures.

### Don't:

- **Don't** build a trading terminal: dense dark panels, flashing red and green,
  urgency to act.
- **Don't** borrow crypto hype: neon, glows, gradient celebration of gains.
- **Don't** default to a generic SaaS dashboard: cool grey, blue buttons,
  interchangeable metric cards.
- **Don't** feel like a bank portal: stiff, form-heavy, impersonal.
- **Don't** make drift, or any one analysis, the centre of the whole product.
- **Don't** copy the legacy screens in `src/routes/` and `src/components/`.
- **Don't** write raw colour, spacing or radius values in component files.
