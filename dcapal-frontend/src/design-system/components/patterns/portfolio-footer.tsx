import * as React from "react";
import { cn } from "../../lib/cn";

export interface PortfolioFooterGroup {
  label: string;
  links: ReadonlyArray<{ label: string; href: string }>;
}

export type PortfolioFooterTone = "dark" | "light" | "warm";

export interface PortfolioFooterProps {
  groups?: ReadonlyArray<PortfolioFooterGroup>;
  tagline?: string;
  copyright?: string;
  /** Selects the surface tone of the footer. */
  tone?: PortfolioFooterTone;
  /** The workspace uses a compact set of links beneath its content. */
  variant?: "sitemap" | "compact";
  className?: string;
}

const helpLink = { label: "Help centre", href: "/docs/help" };
const privacyLink = { label: "Privacy policy", href: "/privacy" };
const termsLink = { label: "Terms of service", href: "/terms" };

const defaultGroups: PortfolioFooterGroup[] = [
  {
    label: "Product",
    links: [
      { label: "My portfolios", href: "/allocate" },
      { label: "Recurring investments", href: "/recurring-investments" },
      { label: "Portfolio settings", href: "/portfolio-settings" },
    ],
  },
  {
    label: "Learn",
    links: [
      { label: "Investing basics", href: "/docs/investing-basics" },
      { label: "DCA strategy", href: "/docs/dca-strategy" },
      { label: "Guides", href: "/docs/guides" },
      helpLink,
    ],
  },
  {
    label: "Company",
    links: [
      { label: "About", href: "/about" },
      { label: "Careers", href: "/careers" },
      { label: "Contact", href: "/contact" },
    ],
  },
  {
    label: "Legal",
    links: [
      termsLink,
      privacyLink,
      { label: "Cookie preferences", href: "/cookies" },
    ],
  },
];

/** Footer with a sitemap or compact links for the portfolio workspace. */
export function PortfolioFooter({
  groups,
  tagline = "Invest regularly. A calmer tomorrow.",
  copyright = "© 2026 DcaPal. All rights reserved.",
  tone = "light",
  variant = "sitemap",
  className,
}: PortfolioFooterProps) {
  if (variant === "compact") {
    const links = groups
      ? groups.flatMap((group) => group.links)
      : [helpLink, privacyLink, termsLink];
    return (
      <footer
        className={cn(
          "ds-portfolio-footer",
          "ds-portfolio-footer--compact",
          `ds-portfolio-footer--${tone}`,
          className
        )}
      >
        <nav aria-label="Footer navigation">
          {links.map((link) => (
            <a key={link.href} href={link.href}>
              {link.label}
            </a>
          ))}
        </nav>
      </footer>
    );
  }
  return (
    <footer
      className={cn(
        "ds-portfolio-footer",
        `ds-portfolio-footer--${tone}`,
        className
      )}
    >
      <div className="ds-portfolio-footer__brand">
        <strong>DcaPal</strong>
        <p>{tagline}</p>
      </div>
      <div className="ds-portfolio-footer__groups">
        {(groups ?? defaultGroups).map((group) => (
          <section key={group.label} aria-labelledby={`footer-${group.label}`}>
            <h2 id={`footer-${group.label}`}>{group.label}</h2>
            <ul>
              {group.links.map((link) => (
                <li key={link.label}>
                  <a href={link.href}>{link.label}</a>
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
      <p className="ds-portfolio-footer__copyright">{copyright}</p>
    </footer>
  );
}
