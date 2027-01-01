import * as React from "react";

/** How long a live region exists before it receives new text, in milliseconds. */
const announcementDelayMs = 100;

/**
 * The text to render inside an always-mounted live region. It follows `text`
 * shortly after, also on the first render, because screen readers announce
 * changes to a region and not the content it was inserted with.
 */
export function useDelayedAnnouncement(text: string): string {
  const [announcement, setAnnouncement] = React.useState("");
  React.useEffect(() => {
    const timer = setTimeout(() => setAnnouncement(text), announcementDelayMs);
    return () => clearTimeout(timer);
  }, [text]);
  return announcement;
}
