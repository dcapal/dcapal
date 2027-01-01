import * as React from "react";

/**
 * Attributes that name what a button edits. Buttons of the same asset or class
 * carry the same value in every layout, so one can stand in for another.
 */
const openerKeys = ["data-edit-asset", "data-edit-class"] as const;

/** What is known about the element that opened an overlay. */
interface Opener {
  element: HTMLElement;
  /** Matches the equivalent button in another layout, when the opener has one. */
  equivalentSelector: string | null;
  /** The holdings collection around the opener; it outlives a layout swap. */
  region: Element | null;
}

/** Whether an element is still in the document and rendered, so focusable. */
function isShown(element: Element): element is HTMLElement {
  return element.isConnected && element.getClientRects().length > 0;
}

/**
 * Remembers the element that opened an overlay so focus can return to it when
 * the overlay closes. Pass `finalFocus` to the overlay and call `remember`
 * from the handler that opens it, while the opener still has focus.
 *
 * The opener can be gone or hidden by then, for example after the viewport
 * crossed 48rem and swapped the table for cards. Focus then goes to the
 * equivalent button, else the collection heading, else the page's main area.
 */
export function useReturnFocus() {
  const opener = React.useRef<Opener | null>(null);

  const remember = React.useCallback(() => {
    const element = document.activeElement;
    if (!(element instanceof HTMLElement) || element === document.body) {
      opener.current = null;
      return;
    }
    const key = openerKeys.find((name) => element.hasAttribute(name));
    opener.current = {
      element,
      equivalentSelector: key
        ? `[${key}="${CSS.escape(element.getAttribute(key) ?? "")}"]`
        : null,
      region: element.closest("[data-focus-region]"),
    };
  }, []);

  /** The element to focus, or `true` to keep the overlay's default. */
  const finalFocus = React.useCallback(() => {
    if (!opener.current) return true;
    const { element, equivalentSelector, region } = opener.current;
    if (isShown(element)) return element;
    const scope = region?.isConnected ? region : document;
    const equivalent = equivalentSelector
      ? Array.from(scope.querySelectorAll(equivalentSelector)).find(isShown)
      : undefined;
    if (equivalent) return equivalent;
    const heading = region?.querySelector("[data-focus-fallback]");
    if (heading && isShown(heading)) return heading;
    const main = document.querySelector("main");
    if (!main) return true;
    // Only made focusable when it is needed as the last resort.
    main.tabIndex = -1;
    return main;
  }, []);

  return { finalFocus, remember };
}
