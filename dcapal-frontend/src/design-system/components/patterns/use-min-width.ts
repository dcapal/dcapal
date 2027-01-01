import * as React from "react";

/**
 * Whether an element is at least `minRem` wide, like a container query, for
 * components that mount one of two layouts rather than hiding one. Attach
 * `ref` to the element; it reads as narrow until measured, before first paint.
 */
export function useMinWidth(minRem: number) {
  const [element, ref] = React.useState<HTMLElement | null>(null);
  const [isWide, setIsWide] = React.useState(false);
  React.useLayoutEffect(() => {
    if (!element) return;
    const measure = () => {
      const rem = parseFloat(
        getComputedStyle(document.documentElement).fontSize
      );
      setIsWide(element.getBoundingClientRect().width >= minRem * rem);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [element, minRem]);
  return { ref, isWide };
}
