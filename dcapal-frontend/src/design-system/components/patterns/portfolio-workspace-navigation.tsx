import * as React from "react";
import { ChevronRight } from "lucide-react";
import { cn } from "../../lib/cn";

/** A destination in the portfolio workspace navigation. */
export interface PortfolioWorkspaceNavItem {
  id: string;
  label: string;
  icon?: React.ReactNode;
  href?: string;
}

/** A named group of portfolio destinations. */
export interface PortfolioWorkspaceNavGroup {
  label: string;
  items: ReadonlyArray<PortfolioWorkspaceNavItem>;
}

/** Navigation content and behavior for both workspace layouts. */
export interface PortfolioWorkspaceNavigationProps {
  portfolioName: string;
  asOf?: string;
  groups: ReadonlyArray<PortfolioWorkspaceNavGroup>;
  selectedItem: string;
  /** Return false when the link should follow its href instead of being handled locally. */
  onSelectItem?: (item: PortfolioWorkspaceNavItem) => boolean | void;
  /** Runs when a destination is selected without a modified link click. */
  onNavigate?: () => void;
  mode?: "tabs" | "drawer";
  className?: string;
}

function WorkspaceNavigation({
  groups,
  selectedItem,
  onSelectItem,
  onNavigate,
  isDrawer,
}: {
  groups: ReadonlyArray<PortfolioWorkspaceNavGroup>;
  selectedItem: string;
  onSelectItem?: (item: PortfolioWorkspaceNavItem) => boolean | void;
  onNavigate?: () => void;
  isDrawer: boolean;
}) {
  return (
    <nav
      className={cn("ds-workspace-nav", isDrawer && "ds-workspace-nav--mobile")}
      aria-label="Portfolio navigation"
    >
      {groups.map((group, index) => (
        <div className="ds-workspace-nav__group" key={group.label}>
          <h2>{group.label}</h2>
          <div className="ds-workspace-nav__items">
            {group.items.map((item) => {
              const content = (
                <>
                  {isDrawer && item.icon ? (
                    <span aria-hidden>{item.icon}</span>
                  ) : null}
                  <span>{item.label}</span>
                  {isDrawer ? <ChevronRight aria-hidden /> : null}
                </>
              );
              const handleNavigationItemClick = (
                event: React.MouseEvent<HTMLElement>
              ) => {
                // Modified link clicks retain the browser's new-tab behavior.
                if (
                  item.href &&
                  (event.metaKey ||
                    event.ctrlKey ||
                    event.shiftKey ||
                    event.altKey ||
                    event.button !== 0)
                )
                  return;
                const handled = onSelectItem?.(item);
                if (onSelectItem && handled !== false) event.preventDefault();
                onNavigate?.();
              };

              return item.href ? (
                <a
                  className="ds-workspace-nav__item"
                  data-active={selectedItem === item.id ? "true" : undefined}
                  aria-current={selectedItem === item.id ? "page" : undefined}
                  href={item.href}
                  key={item.id}
                  onClick={handleNavigationItemClick}
                >
                  {content}
                </a>
              ) : (
                <button
                  type="button"
                  className="ds-workspace-nav__item"
                  data-active={selectedItem === item.id ? "true" : undefined}
                  aria-current={selectedItem === item.id ? "page" : undefined}
                  disabled={!onSelectItem}
                  key={item.id}
                  onClick={handleNavigationItemClick}
                >
                  {content}
                </button>
              );
            })}
          </div>
          {index < groups.length - 1 ? (
            <div className="ds-workspace-nav__separator" />
          ) : null}
        </div>
      ))}
    </nav>
  );
}

/** Portfolio navigation shared by the desktop tab row and mobile drawer. */
export function PortfolioWorkspaceNavigation({
  portfolioName,
  asOf,
  groups,
  selectedItem,
  onSelectItem,
  onNavigate,
  mode = "tabs",
  className,
}: PortfolioWorkspaceNavigationProps) {
  const isDrawer = mode === "drawer";

  return (
    <div
      className={cn(
        "ds-portfolio-navigation",
        isDrawer
          ? "ds-portfolio-navigation--drawer"
          : "ds-portfolio-navigation--tabs",
        className
      )}
    >
      {isDrawer ? (
        <div className="ds-portfolio-navigation__heading">
          <strong>{portfolioName}</strong>
          {asOf ? <span>{asOf}</span> : null}
        </div>
      ) : null}
      <WorkspaceNavigation
        groups={groups}
        selectedItem={selectedItem}
        onSelectItem={onSelectItem}
        onNavigate={onNavigate}
        isDrawer={isDrawer}
      />
    </div>
  );
}
